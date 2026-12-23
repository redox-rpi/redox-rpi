//! The lasting session with the chip while devices are paired: it connects
//! them again whenever they show up, holds the connections, and does what
//! the user asks for meanwhile, so that a keyboard does not lose its
//! connection while it types the answer to `bt pair`. It turns the reports
//! of keyboards into keys.
//!
//! Like [`pair`](crate::pair), nothing here prints or logs names, addresses
//! or keys; a device is named by its number in the list.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::File;
use std::future::{poll_fn, Future};
use std::io;
use std::pin::{pin, Pin};
use std::rc::Rc;
use std::sync::Arc;
use std::task::Poll;
use std::time::Instant as StdInstant;

use bt_hci::cmd::info::ReadLocalVersionInformation;
use embassy_futures::select::{select, select3, Either, Either3};
use embassy_time::{with_timeout, Duration, Instant, Timer};
use trouble_host::prelude::*;

use crate::hci::error;
use crate::host::{self, bond, Bell, Chip, Pool};
use crate::keys::{Change, Keyboard, Mouse, Pointer};
use crate::pair::{self, Client, Seen, Source};
use crate::request::Request;
use crate::store::{self, Device};
use crate::train;

/// What the session needs from btd. All of them return at once; what
/// changes their answer rings the [`Bell`].
pub trait Owner {
    /// The next request, once.
    fn request(&self) -> Option<Request>;
    /// A line for whoever asked.
    fn say(&self, line: String);
    /// The number chosen after `choose`, once.
    fn choice(&self) -> Option<usize>;
    /// Whoever asked is gone.
    fn cancelled(&self) -> bool;
    /// The request is done.
    fn done(&self, result: Result<(), String>);
    fn load(&self) -> io::Result<Vec<Device>>;
    fn save(&self, devices: &[Device]) -> io::Result<()>;
    fn log(&self, line: String);
    /// How many devices are connected now.
    fn connected(&self, count: usize);
    /// A key of a keyboard went down or up. Never log it.
    fn key(&self, change: Change);
    /// A mouse was used.
    fn pointer(&self, change: Pointer);
    /// While a train is driven: the next of `speed`, `stop` or `battery`, once.
    fn command(&self) -> Option<Request> {
        None
    }
}

/// How often the chip is asked whether it still runs its firmware: switching
/// Wi-Fi off or on resets it.
const CHECK: Duration = Duration::from_secs(5);
/// Long enough for a busy computer: without an answer all connections end.
const CHECK_TIMEOUT: Duration = Duration::from_secs(6);
/// A background scan ends after this time and starts again: TrouBLE tells
/// the chip about changed pairings only in between.
const ROUND: Duration = Duration::from_secs(10);
/// How long a device may take until the connection is encrypted.
const ENCRYPT_TIMEOUT: Duration = Duration::from_secs(10);
/// Many devices ask for the encryption themselves. If that comes while ours
/// has started, TrouBLE gives up the connection (its issue 689). So they go
/// first for this time, or for the longer one if that failed.
const THEIR_TURN: [Duration; 2] = [Duration::from_millis(300), Duration::from_secs(2)];
/// The longest pause after failures in a row.
const MAX_PAUSE: u64 = 60;
/// Time to send what ends a connection.
const GOODBYE: Duration = Duration::from_millis(300);

type Id = (u8, [u8; 6]);

fn id(device: &Device) -> Id {
    (device.kind, device.address)
}

/// Allows only LE Secure Connections again, also when a pairing is cancelled.
struct Strict<'a, 'r>(&'a Stack<'r, Chip<'r>, Pool>);

impl Drop for Strict<'_, '_> {
    fn drop(&mut self) {
        self.0.set_secure_connections_only(true);
    }
}

fn id_of(identity: &Identity) -> Id {
    let mut address = [0; 6];
    address.copy_from_slice(identity.addr.addr.raw());
    (identity.addr.kind.as_raw(), address)
}

#[derive(Clone, Copy)]
struct Failed {
    times: u32,
    until: Instant,
}

struct Link<'a> {
    id: Id,
    conn: Connection<'a, Pool>,
    /// Its reports are taken care of.
    read: bool,
}

/// The keys of one connection. Whatever ends it, also a reset of the chip,
/// no key stays down.
struct Keys<'a> {
    keyboard: Keyboard,
    mouse: Mouse,
    owner: &'a dyn Owner,
}

impl Drop for Keys<'_> {
    fn drop(&mut self) {
        self.keyboard.release().into_iter().for_each(|change| self.owner.key(change));
        self.mouse.release().into_iter().for_each(|change| self.owner.pointer(change));
    }
}

struct Session<'a, 'r> {
    stack: &'a Stack<'r, Chip<'r>, Pool>,
    seen: &'a Seen,
    owner: &'a dyn Owner,
    devices: RefCell<Vec<Device>>,
    links: RefCell<Vec<Link<'a>>>,
    /// What sends keys, so that a keyboard that wakes up need not be asked.
    sources: RefCell<BTreeMap<Id, Rc<Vec<Source>>>>,
    /// The timing that devices ask for.
    wishes: RefCell<VecDeque<ConnectionParamsRequest>>,
    failed: RefCell<BTreeMap<Id, Failed>>,
    /// The devices that need the longer one of [`THEIR_TURN`].
    slow: RefCell<BTreeSet<Id>>,
    next: RefCell<Option<Request>>,
}

/// Runs until no device is paired and nobody asks for anything. An error is
/// a chip that does not work any more; it ends all connections, and a
/// request that was being worked on gets no answer.
pub fn run(port: File, bell: &Arc<Bell>, devices: Vec<Device>, owner: &dyn Owner) -> io::Result<()> {
    let seen = Seen::default();
    let unknown = Cell::new(None);
    let chip = host::chip(port.try_clone()?, &unknown, &seen)?;
    let mut resources: HostResources<Pool, { store::MAX_DEVICES }, { store::MAX_DEVICES * 3 }> = HostResources::new();
    let stack = trouble_host::new(chip, &mut resources).set_io_capabilities(IoCapabilities::DisplayOnly).set_secure_connections_only(true).build();
    let session = Session {
        stack: &stack,
        seen: &seen,
        owner,
        devices: RefCell::new(devices),
        links: RefCell::default(),
        sources: RefCell::default(),
        wishes: RefCell::default(),
        failed: RefCell::default(),
        slow: RefCell::default(),
        next: RefCell::default(),
    };
    session.tidy();
    let mut runner = stack.runner();
    let result = host::block_on(&port, bell, async {
        // In this order: one leaves something for the next.
        let devices = select3(session.hold(), session.agree(), select(session.work(), session.listen()));
        match select3(runner.run_with_handler(&seen), session.watch(), devices).await {
            Either3::First(result) => Err(host::stopped(result.err(), &unknown)),
            Either3::Second(()) => Err(error("the chip was reset or does not answer".into())),
            Either3::Third(_) => Ok(()),
        }
    });
    owner.connected(0);
    result
}

impl<'a, 'r> Session<'a, 'r> {
    /// Ends when the chip has lost its firmware or is silent.
    async fn watch(&self) {
        loop {
            Timer::after(CHECK).await;
            match with_timeout(CHECK_TIMEOUT, self.stack.command(ReadLocalVersionInformation::new())).await {
                Ok(Ok(version)) if version.hci_subversion & 0x0fff != 0 => {}
                _ => return,
            }
        }
    }

    /// Takes the events of the connections, for as long as the session runs.
    async fn hold(&self) {
        poll_fn(|cx| {
            let before = self.links.borrow().len();
            self.links.borrow_mut().retain(|link| loop {
                match pin!(link.conn.next()).poll(cx) {
                    Poll::Ready(ConnectionEvent::Disconnected { .. }) => {
                        self.log(link.id, "disconnected");
                        return false;
                    }
                    Poll::Ready(ConnectionEvent::RequestConnectionParams(wish)) => self.wishes.borrow_mut().push_back(wish),
                    Poll::Ready(_) => {}
                    Poll::Pending => return true,
                }
            });
            let now = self.links.borrow().len();
            if now != before {
                self.owner.connected(now);
            }
            Poll::Pending
        })
        .await
    }

    async fn agree(&self) {
        loop {
            let wish = poll_fn(|_| self.wishes.borrow_mut().pop_front().map_or(Poll::Pending, Poll::Ready)).await;
            pair::agree(self.stack, wish).await;
        }
    }

    /// Reads the keys of all connections.
    async fn listen(&self) {
        let mut readers: Vec<Pin<Box<dyn Future<Output = ()> + '_>>> = Vec::new();
        poll_fn(|cx| {
            for link in self.links.borrow_mut().iter_mut().filter(|link| !link.read) {
                link.read = true;
                readers.push(Box::pin(self.read(link.id, link.conn.clone())));
            }
            readers.retain_mut(|reader| reader.as_mut().poll(cx).is_pending());
            Poll::<()>::Pending
        })
        .await
    }

    async fn read(&self, device: Id, conn: Connection<'a, Pool>) {
        let passkey = self.devices.borrow().iter().any(|d| id(d) == device && d.passkey);
        let keys = Keys { keyboard: Keyboard::new(passkey), mouse: Mouse::default(), owner: self.owner };
        let Ok(client) = Client::new(self.stack, &conn).await else { return };
        // The first one ends with the connection.
        if let Either::Second(Err(err)) = select(client.task(), self.keys(device, &client, keys)).await {
            self.log(device, &format!("sends no keys: {err}"));
        }
    }

    async fn keys(&self, device: Id, client: &Client<'_, '_>, mut keys: Keys<'_>) -> Result<(), String> {
        let mut mouse_used = false;
        let mut reports = client.listen_all().map_err(|err| format!("{err:?}"))?;
        loop {
            let known = self.sources.borrow().get(&device).cloned();
            let sources = match known.clone() {
                Some(sources) => sources,
                None => {
                    let found = with_timeout(pair::GATT_TIMEOUT, pair::inputs(client)).await;
                    let sources = Rc::new(found.map_err(|_| "it does not say how")??.1);
                    self.sources.borrow_mut().insert(device, sources.clone());
                    sources
                }
            };
            let switch_on = async {
                for source in sources.iter() {
                    if let Err(err) = client.write_handle(source.switch, &[1, 0]).await {
                        return format!("{err:?}");
                    }
                }
                std::future::pending().await
            };
            let take = async {
                loop {
                    let due = keys.keyboard.due().map_or(Duration::from_secs(3600), |at| at.saturating_duration_since(StdInstant::now()).try_into().unwrap_or(Duration::MIN));
                    let report = with_timeout(due, reports.next()).await;
                    let now = StdInstant::now();
                    if let Some(change) = keys.keyboard.repeat(now) {
                        self.owner.key(change);
                    }
                    let Ok(report) = report else { continue };
                    let Some(source) = sources.iter().find(|source| source.handle == report.handle()) else { continue };
                    let changes = keys.keyboard.report(&source.map, source.handle.into(), source.number, report.as_ref(), now);
                    changes.into_iter().for_each(|change| self.owner.key(change));
                    let changes = keys.mouse.report(&source.map, source.handle.into(), source.number, report.as_ref());
                    if !changes.is_empty() && !std::mem::replace(&mut mouse_used, true) {
                        self.log(device, "is used as a mouse");
                    }
                    changes.into_iter().for_each(|change| self.owner.pointer(change));
                    if keys.keyboard.ignored() {
                        self.log(device, "sends keys, but it was paired without a passkey: ignored");
                    }
                }
            };
            match select(switch_on, take).await {
                // What it said earlier is no longer right: ask again.
                Either::First(_) if known.is_some() => drop(self.sources.borrow_mut().remove(&device)),
                Either::First(err) => return Err(err),
                Either::Second(never) => never,
            }
        }
    }

    fn log(&self, device: Id, what: &str) {
        if let Some(i) = self.devices.borrow().iter().position(|d| id(d) == device) {
            self.owner.log(format!("device {} {what}", i + 1));
        }
    }

    fn linked(&self, device: &Device) -> bool {
        self.links.borrow().iter().any(|link| link.id == id(device))
    }

    /// Somebody wants something.
    fn asked(&self) -> bool {
        let mut next = self.next.borrow_mut();
        if next.is_none() {
            *next = self.owner.request();
        }
        next.is_some()
    }

    /// Waits until `what` says yes, but not longer than `time`. Everything
    /// that can change an answer wakes the whole session.
    async fn until(&self, time: Duration, what: impl Fn() -> bool) {
        let yes = poll_fn(|_| if what() { Poll::Ready(()) } else { Poll::Pending });
        let _ = with_timeout(time, yes).await;
    }

    async fn work(&self) {
        loop {
            if self.asked() {
                let request = self.next.borrow_mut().take();
                if let Some(request) = request {
                    self.answer(request).await;
                }
                continue;
            }
            if self.devices.borrow().is_empty() {
                // For a connection that was just ended.
                Timer::after(GOODBYE).await;
                return;
            }
            let missing = self.missing();
            if missing.is_empty() {
                self.until(self.pause(), || self.asked() || !self.missing().is_empty()).await;
                continue;
            }
            if let Some((device, address)) = self.look_for(&missing).await {
                self.connect(&device, address).await;
            }
        }
    }

    /// The devices to look for now.
    fn missing(&self) -> Vec<Device> {
        let failed = self.failed.borrow();
        let now = Instant::now();
        let due = |d: &&Device| !self.linked(d) && failed.get(&id(d)).is_none_or(|f| f.until <= now);
        self.devices.borrow().iter().filter(due).cloned().collect()
    }

    /// Until the next device may be tried again.
    fn pause(&self) -> Duration {
        let now = Instant::now();
        let next = self.failed.borrow().values().map(|f| f.until).filter(|until| *until > now).min();
        next.map_or(Duration::from_secs(MAX_PAUSE), |until| until - now)
    }

    /// Scans until one of the devices advertises, with a quarter of the
    /// radio's time, because Wi-Fi uses the same antenna.
    async fn look_for(&self, devices: &[Device]) -> Option<(Device, Address)> {
        let found = || {
            devices.iter().find_map(|device| {
                let identity = bond(device).identity;
                self.seen.address(|address| identity.match_address(address)).map(|address| (device.clone(), address))
            })
        };
        self.seen.clear();
        let scan = async {
            let mut central = self.stack.central();
            let mut scanner = Scanner::new(&mut central);
            let config = ScanConfig { active: false, interval: Duration::from_millis(100), window: Duration::from_millis(25), ..Default::default() };
            let Ok(session) = scanner.scan(&config).await else { return };
            self.until(ROUND, || self.asked() || found().is_some()).await;
            session.stop().await;
        };
        scan.await;
        found()
    }

    async fn connect(&self, device: &Device, address: Address) {
        let tries = self.failed.borrow().get(&id(device)).map_or(0, |f| f.times);
        // The other one at every second try.
        let slow = self.slow.borrow().contains(&id(device)) != (tries % 2 == 1);
        let attempt = async {
            let conn = pair::connect(self.stack, address).await?;
            // A device that lost its key must not get a new one here.
            conn.set_bondable(false).map_err(|err| format!("cannot be encrypted: {err:?}"))?;
            pair::encrypt(self.stack, &conn, THEIR_TURN[usize::from(slow)], ENCRYPT_TIMEOUT).await?;
            Ok::<_, String>(conn)
        };
        // A request goes first; the device is found again after it.
        let result = match select(attempt, self.until(Duration::from_secs(3600), || self.asked())).await {
            Either::First(result) => result,
            Either::Second(()) => return,
        };
        match result {
            Ok(conn) => {
                self.failed.borrow_mut().remove(&id(device));
                if slow {
                    self.slow.borrow_mut().insert(id(device));
                } else {
                    self.slow.borrow_mut().remove(&id(device));
                }
                self.link(device, conn);
            }
            Err(err) => {
                // Once per series: a device without its key would fill the log.
                if tries == 0 {
                    self.log(id(device), &format!("not connected: {err}"));
                }
                let pause = Duration::from_secs((1 << tries.min(6)).min(MAX_PAUSE));
                self.failed.borrow_mut().insert(id(device), Failed { times: tries.saturating_add(1), until: Instant::now() + pause });
            }
        }
    }

    fn link(&self, device: &Device, conn: Connection<'a, Pool>) {
        let mut links = self.links.borrow_mut();
        links.push(Link { id: id(device), conn, read: false });
        self.owner.connected(links.len());
        self.log(id(device), "connected");
    }

    /// Makes TrouBLE's pairings and the connections match the list.
    fn tidy(&self) {
        let devices = self.devices.borrow();
        let known: Vec<Identity> = self.stack.with_bond_information(|bonds| bonds.iter().map(|b| b.identity).collect());
        for identity in &known {
            if !devices.iter().any(|d| id(d) == id_of(identity)) {
                let _ = self.stack.remove_bond_information(*identity);
            }
        }
        for device in devices.iter().filter(|d| !known.iter().any(|identity| id(d) == id_of(identity))) {
            let _ = self.stack.add_bond_information(bond(device));
        }
        self.failed.borrow_mut().retain(|failed, _| devices.iter().any(|d| id(d) == *failed));
        let mut links = self.links.borrow_mut();
        self.sources.borrow_mut().retain(|source, _| devices.iter().any(|d| id(d) == *source));
        links.retain(|link| {
            let keep = devices.iter().any(|d| id(d) == link.id);
            if !keep {
                link.conn.disconnect();
            }
            keep
        });
        self.owner.connected(links.len());
    }

    /// Takes the list from its file, which is always right.
    fn load(&self) -> Result<(), String> {
        *self.devices.borrow_mut() = self.owner.load().map_err(|err| err.to_string())?;
        self.tidy();
        Ok(())
    }

    fn save(&self, devices: Vec<Device>) -> Result<(), String> {
        self.owner.save(&devices).map_err(|err| err.to_string())?;
        *self.devices.borrow_mut() = devices;
        self.tidy();
        Ok(())
    }

    async fn answer(&self, request: Request) {
        // It handles the end itself: the motors brake first.
        if request == Request::Train {
            let result = train::drive(self.stack, self.seen, self.owner).await;
            self.owner.done(result);
            return;
        }
        let work = async {
            match request {
                Request::List => {
                    self.load()?;
                    let lines = store::lines(&self.devices.borrow(), |device| self.linked(device));
                    lines.into_iter().for_each(|line| self.owner.say(line));
                    Ok(())
                }
                Request::Forget(number) => {
                    self.load()?;
                    let devices = store::without(&self.devices.borrow(), number)?;
                    self.save(devices)
                }
                Request::Scan(seconds) => {
                    self.seen.clear();
                    pair::scan(self.stack, Duration::from_secs(seconds), || false).await?;
                    self.seen.lines().into_iter().for_each(|line| self.owner.say(line));
                    Ok(())
                }
                Request::Pair { verbose } => {
                    self.seen.verbose(verbose);
                    let result = self.pair().await;
                    if let Err(err) = &result {
                        self.seen.step(|| format!("not paired: {err}"));
                    }
                    result
                }
                Request::Hubs(seconds) => {
                    let lines = train::hubs(self.stack, self.seen, self.owner, seconds).await?;
                    lines.into_iter().for_each(|line| self.owner.say(line));
                    Ok(())
                }
                Request::Choose(_) => Err("nothing to choose".into()),
                Request::Train => unreachable!("handled above"),
                Request::Speed(_) | Request::Stop | Request::Battery => Err("no train is driven".into()),
            }
        };
        let result = match select(work, self.until(Duration::from_secs(3600), || self.owner.cancelled())).await {
            Either::First(result) => result,
            Either::Second(()) => Ok(()),
        };
        if result.is_err() || self.owner.cancelled() {
            // What a pairing left behind. A device that was dropped half way
            // is told, or it would wait for us and not advertise.
            self.tidy();
            Timer::after(GOODBYE).await;
        }
        // With what was sent last.
        self.seen.tell(self.owner);
        self.seen.verbose(false);
        self.owner.done(result);
    }

    async fn pair(&self) -> Result<(), String> {
        // Before the user does anything: can the key be stored at all?
        self.load()?;
        if self.devices.borrow().len() >= store::MAX_DEVICES {
            return Err(format!("{} devices are paired already; forget one first", store::MAX_DEVICES));
        }
        let chosen = pair::choose(self.stack, self.seen, self.owner).await?;
        // A device that is in the list and wants to be paired again: with the
        // old key it would only be encrypted.
        let old = self.stack.with_bond_information(|bonds| bonds.iter().map(|b| b.identity).find(|i| i.match_address(&chosen.address)));
        if let Some(identity) = old {
            let _ = self.stack.remove_bond_information(identity);
        }
        // The older pairing only here, never when a paired device comes back.
        self.stack.set_secure_connections_only(false);
        let _strict = Strict(self.stack);
        let (device, conn, sources) = pair::pair(self.stack, self.seen, &chosen, self.owner).await?;
        let mut devices = self.owner.load().map_err(|err| err.to_string())?;
        store::add(&mut devices, device.clone());
        // From here on it may not change its key.
        conn.set_bondable(false).map_err(|err| format!("cannot keep the connection: {err:?}"))?;
        self.links.borrow_mut().retain(|link| link.id != id(&device));
        self.save(devices)?;
        self.sources.borrow_mut().insert(id(&device), Rc::new(sources));
        self.log(id(&device), "paired");
        self.link(&device, conn);
        Ok(())
    }
}
