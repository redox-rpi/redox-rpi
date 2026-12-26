//! The lasting session with the chip while devices are paired: it connects
//! them again whenever they show up, holds the connections, and does what
//! the user asks for meanwhile, so that a keyboard does not lose its
//! connection while it types the answer to `bt pair`.
//!
//! Like [`pair`](crate::pair), nothing here prints or logs names, addresses
//! or keys; a device is named by its number in the list.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::future::{poll_fn, Future};
use std::io;
use std::pin::{pin, Pin};
use std::sync::Arc;
use std::task::{Poll, Waker};

use bt_hci::cmd::info::ReadLocalVersionInformation;
use embassy_futures::select::{select, select4, Either, Either4};
use embassy_time::{with_timeout, Duration, Instant, Timer};
use trouble_host::prelude::*;

use crate::classic::{self, Classic};
use crate::avdtp::{self, Change};
use crate::btaudio::{self, BtAudio};
use crate::{hid, hogp, l2cap, sdp};
use crate::hci::error;
use crate::host::{self, bond, Bell, Chip, Pool};
use crate::pair::{self, Chosen, Seen};
use crate::request::Request;
use crate::rules;
use crate::store::{self, Device};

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
    /// The lines of `/scheme/bt/devices` and the number of the device the
    /// sound plays to, whenever they may have changed.
    fn devices(&self, lines: Vec<String>, audio: Option<usize>);
    /// The devices that were disconnected on request (#1497 step 9): btd
    /// leaves them alone until `connect`. By address; never shown.
    fn held(&self) -> BTreeSet<[u8; 6]>;
    fn hold(&self, address: [u8; 6], held: bool);
}

/// How often the chip is asked whether it still runs its firmware: switching
/// Wi-Fi off or on resets it.
const CHECK: Duration = Duration::from_secs(5);
const CHECK_TIMEOUT: Duration = Duration::from_secs(2);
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
/// How long a controller that connected by itself gets to open its HID
/// channels before btd opens them (#1551).
const HID_THEIRS: Duration = Duration::from_secs(2);

type Id = (u8, [u8; 6]);

fn id(device: &Device) -> Id {
    (device.kind, device.address)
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

struct Session<'a, 'r> {
    stack: &'a Stack<'r, Chip<'r>, Pool>,
    /// Classic Bluetooth next to TrouBLE.
    classic: &'a RefCell<Classic>,
    seen: &'a Seen,
    owner: &'a dyn Owner,
    devices: RefCell<Vec<Device>>,
    links: RefCell<Vec<(Id, Connection<'a, Pool>)>>,
    failed: RefCell<BTreeMap<Id, Failed>>,
    /// The devices that need the longer one of [`THEIR_TURN`].
    slow: RefCell<BTreeSet<Id>>,
    next: RefCell<Option<Request>>,
    /// The classic devices that were connected at the last look.
    classic_up: RefCell<BTreeSet<[u8; 6]>>,
    count: Cell<usize>,
    /// The sound output btd serves (`/scheme/btaudio`).
    audio: &'a Arc<BtAudio>,
    bell: &'a Arc<Bell>,
    /// The stream to headphones, and their number (#1497 step 7).
    playing: RefCell<Option<(usize, avdtp::Stream)>>,
    /// Headphones that get no stream by themselves until they connect again:
    /// `bt audio off`, a failed start, or they ended the stream.
    quiet: RefCell<BTreeSet<[u8; 6]>>,
    /// Connected game controllers and their HID channels (#1551).
    hid: RefCell<BTreeMap<[u8; 6], hid::Link>>,
    /// Controllers whose HID failed or ended while they stayed connected:
    /// not again until they connect again.
    hid_quiet: RefCell<BTreeSet<[u8; 6]>>,
    /// LE game controllers (HID over GATT, #1551 step 5): one GATT client
    /// per connected LE device; it ends by itself for one without a gamepad.
    /// The number is shared with the client's log lines and follows a forget.
    le_hid: RefCell<Vec<(Id, Rc<Cell<usize>>, LeHid<'a>)>>,
    /// Wakes [`le_hid_watch`](Self::le_hid_watch) for a new one.
    le_hid_waker: RefCell<Option<Waker>>,
}

/// An LE controller's GATT client while its link runs.
type LeHid<'a> = Pin<Box<dyn Future<Output = hogp::Ended> + 'a>>;

/// Runs until no device is paired and nobody asks for anything. An error is
/// a chip that does not work any more; it ends all connections, and a
/// request that was being worked on gets no answer.
pub fn run(port: File, bell: &Arc<Bell>, devices: Vec<Device>, owner: &dyn Owner, audio: &Arc<BtAudio>) -> io::Result<()> {
    let seen = Seen::default();
    let unknown = Cell::new(None);
    let (chip, classic) = host::chip(port.try_clone()?, &unknown)?;
    let mut resources: HostResources<Pool, { store::MAX_DEVICES }, { store::MAX_DEVICES * 3 }> = HostResources::new();
    let stack = trouble_host::new(chip, &mut resources).set_io_capabilities(IoCapabilities::DisplayOnly).build();
    let session = Session {
        stack: &stack,
        classic: &classic,
        seen: &seen,
        owner,
        devices: RefCell::new(devices),
        links: RefCell::default(),
        failed: RefCell::default(),
        slow: RefCell::default(),
        next: RefCell::default(),
        classic_up: RefCell::default(),
        count: Cell::new(0),
        audio,
        bell,
        playing: RefCell::default(),
        quiet: RefCell::default(),
        hid: RefCell::default(),
        hid_quiet: RefCell::default(),
        le_hid: RefCell::default(),
        le_hid_waker: RefCell::default(),
    };
    session.tidy();
    let mut runner = stack.runner();
    let result = host::block_on(&port, bell, async {
        match select4(runner.run_with_handler(&seen), session.watch(), session.hold(), session.work()).await {
            Either4::First(result) => Err(host::stopped(result.err(), &unknown)),
            Either4::Second(()) => Err(error("the chip was reset or does not answer".into())),
            Either4::Third(()) | Either4::Fourth(()) => Ok(()),
        }
    });
    // The headphones are gone with the session.
    audio.stop();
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
            self.links.borrow_mut().retain(|(id, conn)| loop {
                match pin!(conn.next()).poll(cx) {
                    Poll::Ready(ConnectionEvent::Disconnected { .. }) => {
                        self.log(*id, "disconnected");
                        return false;
                    }
                    Poll::Ready(_) => {}
                    Poll::Pending => return true,
                }
            });
            // Classic links come and go by the events that classic::serve takes.
            let up: BTreeSet<[u8; 6]> = {
                let classic = self.classic.borrow();
                classic.links.keys().filter(|a| classic.keys.contains_key(*a) && classic.encrypted(a)).copied().collect()
            };
            self.classic.borrow_mut().held = self.owner.held();
            let old = self.classic_up.replace(up.clone());
            for address in old.difference(&up) {
                self.quiet.borrow_mut().remove(address);
                self.log((store::BREDR, *address), "disconnected");
            }
            for address in up.difference(&old) {
                self.log((store::BREDR, *address), "connected");
            }
            self.report();
            Poll::Pending
        })
        .await
    }

    fn log(&self, device: Id, what: &str) {
        if let Some(i) = self.devices.borrow().iter().position(|d| id(d) == device) {
            self.owner.log(format!("device {} {what}", i + 1));
        }
    }

    fn linked(&self, device: &Device) -> bool {
        if device.classic() {
            let classic = self.classic.borrow();
            return classic.keys.contains_key(&device.address) && classic.encrypted(&device.address);
        }
        self.links.borrow().iter().any(|(link, _)| *link == id(device))
    }

    /// Tells btd how many devices are connected, if that changed.
    fn report(&self) {
        let count = self.links.borrow().len() + self.classic_up.borrow().len();
        if self.count.replace(count) != count {
            self.owner.connected(count);
        }
        let held = self.owner.held();
        let playing = self.playing.try_borrow().ok().and_then(|p| p.as_ref().map(|(n, _)| *n));
        let lines: Vec<String> = self.devices.borrow().iter().enumerate().map(|(i, d)| {
            let state = if self.linked(d) { "connected" } else if held.contains(&d.address) { "held" } else { "disconnected" };
            store::api_line(i + 1, d, state, playing == Some(i + 1))
        }).collect();
        self.owner.devices(lines, playing);
    }

    /// The paired device with this number.
    fn numbered(&self, number: usize) -> Result<Device, String> {
        self.devices.borrow().get(number.wrapping_sub(1)).cloned().ok_or_else(|| "there is no paired device with this number".into())
    }

    /// Paired headphones that are connected while nothing plays: the stream
    /// starts by itself (#1497 step 9), so sound plays in them after a
    /// reboot with no command typed.
    fn audio_due(&self) -> Option<usize> {
        if self.playing.try_borrow().map_or(true, |p| p.is_some()) {
            return None;
        }
        let quiet = self.quiet.borrow();
        let devices = self.devices.borrow();
        let due = |d: &Device| d.classic() && rules::classic_audio(d.class) && !quiet.contains(&d.address) && self.linked(d);
        devices.iter().position(due).map(|i| i + 1)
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
        // classic::serve and the watches never end.
        select4(self.requests_and_devices(), classic::serve(self.classic), self.stream_watch(), select(self.hid_watch(), self.le_hid_watch())).await;
    }

    /// Plays to paired headphones (#1497 step 7): sets an AVDTP stream up
    /// and hands it to btaudio, so `audio-output bt` sends the sound there.
    async fn audio_on(&self, number: usize) -> Result<(), String> {
        self.audio_off().await;
        self.load()?;
        let device = self.devices.borrow().get(number.wrapping_sub(1)).cloned().ok_or("there is no paired device with this number")?;
        if !device.classic() {
            return Err("this is not a classic device".into());
        }
        classic::connect(self.classic, device.address, 1).await?;
        classic::secure(self.classic, device.address, std::time::Duration::from_secs(10)).await?;
        let stream = avdtp::start(self.classic, device.address).await?;
        if let Err(err) = self.play(&stream) {
            let _ = avdtp::stop(self.classic, stream).await;
            return Err(err);
        }
        self.owner.say(format!("audio: {}, up to {} bytes of frames per packet", avdtp::describe(&stream.config), stream.payload_max));
        self.owner.log(format!("audio: device {number} playing"));
        *self.playing.borrow_mut() = Some((number, stream));
        Ok(())
    }

    /// `connect <number>`: btd connects the device again from now on, now
    /// first; headphones also get the sound.
    async fn connect_request(&self, number: usize) -> Result<(), String> {
        self.load()?;
        let device = self.numbered(number)?;
        self.owner.hold(device.address, false);
        self.quiet.borrow_mut().remove(&device.address);
        self.failed.borrow_mut().remove(&id(&device));
        if device.classic() {
            self.classic.borrow_mut().held.remove(&device.address);
            classic::connect(self.classic, device.address, 1).await?;
            classic::secure(self.classic, device.address, std::time::Duration::from_secs(10)).await?;
        } else if !self.linked(&device) {
            let found = with_timeout(Duration::from_secs(30), self.look_for(std::slice::from_ref(&device))).await;
            let Ok(Some((device, address))) = found else {
                return Err("the device did not show up; btd keeps looking for it".into());
            };
            self.connect(&device, address).await;
            if !self.linked(&device) {
                return Err("the device did not connect; btd tries again".into());
            }
        }
        self.report();
        self.owner.say(format!("connect: device {number} connected"));
        if device.classic() && rules::classic_audio(device.class) && self.playing.borrow().is_none() {
            self.audio_on(number).await?;
        }
        Ok(())
    }

    /// `disconnect <number>`: ends the connection and holds the device
    /// until `connect` or a restart of btd.
    async fn disconnect_request(&self, number: usize) -> Result<(), String> {
        self.load()?;
        let device = self.numbered(number)?;
        self.owner.hold(device.address, true);
        if self.playing.borrow().as_ref().is_some_and(|(n, _)| *n == number) {
            self.audio_off().await;
        }
        self.hid_end(&device.address);
        self.le_hid_end(id(&device));
        if device.classic() {
            self.classic.borrow_mut().held.insert(device.address);
            classic::disconnect(self.classic, &device.address);
        } else {
            self.links.borrow().iter().filter(|(link, _)| *link == id(&device)).for_each(|(_, conn)| conn.disconnect());
        }
        self.until(Duration::from_secs(5), || !self.linked(&device)).await;
        if self.linked(&device) {
            return Err("the device is still connected".into());
        }
        self.report();
        self.owner.say(format!("disconnect: device {number} held"));
        Ok(())
    }

    /// Hands a started stream to btaudio.
    fn play(&self, stream: &avdtp::Stream) -> Result<(), String> {
        let media = avdtp::Media::new();
        self.classic.borrow_mut().media = Some((stream.media, media.clone()));
        let bell = self.bell.clone();
        let sink = avdtp::Sink::new(media, Arc::new(move || bell.ring()));
        let started = btaudio::Stream { config: stream.config, payload_max: stream.payload_max, sink: Box::new(sink) };
        self.audio.start(started).map_err(|err| format!("btaudio refused the stream: {err:?}"))
    }

    /// btaudio stops; the stream stays set up.
    fn silence(&self) {
        self.audio.stop();
        if let Some((_, media)) = self.classic.borrow_mut().media.take() {
            media.close();
        }
    }

    /// Ends the stream, if there is one.
    async fn audio_off(&self) -> bool {
        let Some((_, stream)) = self.playing.borrow_mut().take() else { return false };
        self.silence();
        let _ = avdtp::stop(self.classic, stream).await;
        true
    }

    /// Answers the headphones while a stream is set up: they may suspend,
    /// start or end it.
    async fn stream_watch(&self) {
        poll_fn(|_| {
            for _ in 0..8 {
                let mut playing = self.playing.borrow_mut();
                let Some((number, stream)) = playing.as_mut() else { break };
                let change = avdtp::commands(&mut self.classic.borrow_mut(), stream);
                let number = *number;
                match change {
                    None => break,
                    Some(Change::Started) => {
                        let started = self.play(stream);
                        drop(playing);
                        match started {
                            Ok(()) => self.owner.log(format!("audio: device {number} started the stream")),
                            Err(err) => self.owner.log(format!("audio: device {number} started the stream, but {err}")),
                        }
                    }
                    Some(Change::Suspended) => {
                        drop(playing);
                        self.silence();
                        self.owner.log(format!("audio: device {number} suspended the stream"));
                    }
                    Some(Change::Ended(why)) => {
                        *playing = None;
                        drop(playing);
                        self.silence();
                        // Not again by itself while they stay connected.
                        if let Ok(device) = self.numbered(number) {
                            if self.linked(&device) {
                                self.quiet.borrow_mut().insert(device.address);
                            }
                        }
                        self.owner.log(format!("audio: device {number}: {why}"));
                    }
                }
            }
            Poll::Pending::<()>
        })
        .await
    }

    /// A paired game controller that is connected and encrypted but has no
    /// HID channels yet (#1551).
    fn hid_due(&self) -> Option<usize> {
        let (Ok(hid), Ok(mut quiet), Ok(devices)) = (self.hid.try_borrow(), self.hid_quiet.try_borrow_mut(), self.devices.try_borrow()) else {
            return None;
        };
        // Gone since: they may try again when they are back.
        quiet.retain(|address| devices.iter().any(|d| d.address == *address && self.linked(d)));
        let due = |d: &Device| {
            d.classic() && rules::classic_controller(d.class) && !hid.contains_key(&d.address) && !quiet.contains(&d.address) && self.linked(d)
        };
        devices.iter().position(due).map(|i| i + 1)
    }

    /// Reads the controller's report descriptor, opens its HID channels (or
    /// takes the ones it opened) and sends its reports to inputd.
    async fn hid_on(&self, number: usize) -> Result<(), String> {
        let device = self.numbered(number)?;
        let records = sdp::read(self.classic, device.address).await?;
        let descriptor = hid::report_descriptor(&records).ok_or("it offers no HID report descriptor")?;
        // For a controller that maps wrongly: what it says it is.
        let hex: Vec<String> = descriptor.iter().map(|b| format!("{b:02x}")).collect();
        self.owner.log(format!("hid: device {number} report descriptor: {}", hex.join(" ")));
        let controller = hid::Controller::from_records(&records).ok_or("its HID descriptor has no game controller report")?;
        let (control, interrupt) = self.hid_channels(device.address).await?;
        let sink = match hid::Producer::open() {
            Ok(producer) => producer,
            Err(err) => {
                let _ = l2cap::close(self.classic, interrupt).await;
                let _ = l2cap::close(self.classic, control).await;
                return Err(format!("inputd: {err}"));
            }
        };
        self.owner.log(format!("hid: device {number}: {}", controller.describe()));
        self.hid.borrow_mut().insert(device.address, hid::Link { number, control, interrupt, controller, sink: Box::new(sink) });
        Ok(())
    }

    /// The control and interrupt channel: the controller's own if it opens
    /// them (it woke up and connected), else ours, control first.
    async fn hid_channels(&self, address: [u8; 6]) -> Result<(u16, u16), String> {
        let theirs = || {
            let c = self.classic.borrow();
            let handle = c.links.get(&address)?.handle;
            let open = |psm| {
                let found = c.l2cap.channels.values().find(|ch| ch.handle == handle && ch.incoming && ch.psm == psm && ch.phase == l2cap::Phase::Open);
                found.map(|ch| ch.local)
            };
            Some((open(hid::PSM_CONTROL)?, open(hid::PSM_INTERRUPT)?))
        };
        self.until(HID_THEIRS, || theirs().is_some()).await;
        if let Some(both) = theirs() {
            return Ok(both);
        }
        let control = l2cap::open(self.classic, address, hid::PSM_CONTROL).await?;
        match l2cap::open(self.classic, address, hid::PSM_INTERRUPT).await {
            Ok(interrupt) => Ok((control, interrupt)),
            Err(err) => {
                let _ = l2cap::close(self.classic, control).await;
                Err(err)
            }
        }
    }

    /// Ends a controller's HID: what it held is let go.
    fn hid_end(&self, address: &[u8; 6]) {
        let link = self.hid.borrow_mut().remove(address);
        if let Some(mut link) = link {
            link.end();
            self.owner.log(format!("hid: device {} ended", link.number));
        }
    }

    /// Sends the controllers' reports to inputd as they come; ends a
    /// controller whose interrupt channel or connection went.
    async fn hid_watch(&self) {
        poll_fn(|_| {
            let mut ended = Vec::new();
            if let (Ok(mut hid), Ok(mut c)) = (self.hid.try_borrow_mut(), self.classic.try_borrow_mut()) {
                for (address, link) in hid.iter_mut() {
                    // The control channel carries answers we do not ask for.
                    if let Some(ch) = c.l2cap.channels.get_mut(&link.control) {
                        ch.received.clear();
                    }
                    // Every open interrupt channel of the link: a controller
                    // may open its own pair while btd opens one (#1551).
                    let Some(handle) = c.links.get(address).map(|l| l.handle) else {
                        ended.push(*address);
                        continue;
                    };
                    let mut frames = Vec::new();
                    let mut newest = None;
                    for ch in c.l2cap.channels.values_mut() {
                        if ch.handle == handle && ch.psm == hid::PSM_INTERRUPT && ch.phase == l2cap::Phase::Open && ch.failed.is_none() {
                            frames.extend(ch.received.drain(..));
                            newest = Some(ch.local);
                        }
                    }
                    match newest {
                        Some(local) => {
                            link.interrupt = local;
                            link.frames(frames);
                        }
                        None => ended.push(*address),
                    }
                }
            }
            for address in ended {
                self.hid_end(&address);
                if self.devices.borrow().iter().any(|d| d.address == address && self.linked(d)) {
                    self.hid_quiet.borrow_mut().insert(address);
                }
            }
            Poll::Pending::<()>
        })
        .await
    }

    async fn requests_and_devices(&self) {
        let setup = classic::setup(self.classic).await;
        let (le, acl) = {
            let router = &self.classic.borrow().router;
            let le = match router.le_buffers {
                Some((0, _)) => "shared with ACL".to_string(),
                Some((len, count)) => format!("{len}x{count}"),
                None => "?".into(),
            };
            (le, router.acl_buffers.map_or("?".into(), |(len, count)| format!("{len}x{count}")))
        };
        self.owner.log(format!("classic: {setup}; ACL buffers {acl}, LE buffers {le}"));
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
            if let Some(number) = self.audio_due() {
                if let Err(err) = self.audio_on(number).await {
                    self.owner.log(format!("audio: device {number}: {err}"));
                    if let Ok(device) = self.numbered(number) {
                        self.quiet.borrow_mut().insert(device.address);
                    }
                }
                continue;
            }
            if let Some(number) = self.hid_due() {
                if let Err(err) = self.hid_on(number).await {
                    self.owner.log(format!("hid: device {number}: {err}"));
                    if let Ok(device) = self.numbered(number) {
                        self.hid_quiet.borrow_mut().insert(device.address);
                    }
                }
                continue;
            }
            let missing = self.missing();
            if missing.is_empty() {
                self.until(self.pause(), || {
                    self.asked() || !self.missing().is_empty() || self.audio_due().is_some() || self.hid_due().is_some()
                })
                .await;
                continue;
            }
            if let Some(device) = missing.iter().find(|d| d.classic()) {
                self.connect_classic(device).await;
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
        let held = self.owner.held();
        let due = |d: &&Device| !self.linked(d) && !held.contains(&d.address) && failed.get(&id(d)).is_none_or(|f| f.until <= now);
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
            pair::encrypt(&conn, THEIR_TURN[usize::from(slow)], ENCRYPT_TIMEOUT).await?;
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

    /// Starts the GATT client of an LE device that was linked: it reads the
    /// report map and, for a game controller, sends its reports to inputd
    /// until the link goes (#1551 step 5). Keyboards and mice are left alone.
    fn le_hid_on(&self, device: &Device, conn: Connection<'a, Pool>) {
        let Some(number) = self.devices.borrow().iter().position(|d| id(d) == id(device)).map(|i| i + 1) else { return };
        let (stack, owner) = (self.stack, self.owner);
        let number = Rc::new(Cell::new(number));
        let shown = number.clone();
        let client = Box::pin(async move {
            let say = |line: String| owner.log(format!("hid: device {}{line}", shown.get()));
            let open = || hid::Producer::open().map(|p| Box::new(p) as Box<dyn hid::Sink>);
            hogp::run(stack, &conn, open, &say).await
        });
        self.le_hid_end(id(device));
        self.le_hid.borrow_mut().push((id(device), number, client));
        if let Some(waker) = self.le_hid_waker.borrow_mut().take() {
            waker.wake();
        }
    }

    /// Ends an LE controller's GATT client; what it held is let go.
    fn le_hid_end(&self, device: Id) {
        let ended: Vec<_> = {
            let mut running = self.le_hid.borrow_mut();
            let (gone, kept) = running.drain(..).partition(|(i, _, _)| *i == device);
            *running = kept;
            gone
        };
        // Dropped outside the borrow: the drop sends the releases.
        for (_, number, client) in ended {
            drop(client);
            self.owner.log(format!("hid: device {} ended", number.get()));
        }
    }

    /// After a forget the devices behind it move up one number: the
    /// controllers' log lines follow.
    fn renumber(&self) {
        let devices = self.devices.borrow();
        let number = |device: &Id| devices.iter().position(|d| id(d) == *device).map(|i| i + 1);
        for (device, shown, _) in self.le_hid.borrow().iter() {
            if let Some(n) = number(device) {
                shown.set(n);
            }
        }
        for (address, link) in self.hid.borrow_mut().iter_mut() {
            if let Some(n) = number(&(store::BREDR, *address)) {
                link.number = n;
            }
        }
    }

    /// Runs the LE controllers' GATT clients.
    async fn le_hid_watch(&self) {
        poll_fn(|cx| {
            *self.le_hid_waker.borrow_mut() = Some(cx.waker().clone());
            let mut done = Vec::new();
            if let Ok(mut running) = self.le_hid.try_borrow_mut() {
                running.retain_mut(|(_, number, client)| match client.as_mut().poll(cx) {
                    Poll::Pending => true,
                    Poll::Ready(ended) => {
                        done.push((number.get(), ended));
                        false
                    }
                });
            }
            for (number, ended) in done {
                match ended {
                    hogp::Ended::NoGamepad => {}
                    hogp::Ended::Gone => self.owner.log(format!("hid: device {number} ended")),
                    hogp::Ended::Failed(err) => self.owner.log(format!("hid: device {number}: {err}")),
                }
            }
            Poll::Pending::<()>
        })
        .await
    }

    fn link(&self, device: &Device, conn: Connection<'a, Pool>) {
        self.le_hid_on(device, conn.clone());
        self.links.borrow_mut().push((id(device), conn));
        self.report();
        self.log(id(device), "connected");
    }

    /// Connects a paired classic device with its stored key: pages it, or
    /// takes the link it made itself. [`hold`](Self::hold) logs it.
    async fn connect_classic(&self, device: &Device) {
        let tries = self.failed.borrow().get(&id(device)).map_or(0, |f| f.times);
        let attempt = async {
            // R1: what most devices use; the inquiry's mode is not stored.
            classic::connect(self.classic, device.address, 1).await?;
            // Many devices authenticate themselves at once.
            Timer::after(THEIR_TURN[0]).await;
            classic::secure(self.classic, device.address, std::time::Duration::from_secs(ENCRYPT_TIMEOUT.as_secs())).await
        };
        let result = match select(attempt, self.until(Duration::from_secs(3600), || self.asked())).await {
            Either::First(result) => result,
            Either::Second(()) => return,
        };
        match result {
            Ok(()) => {
                self.failed.borrow_mut().remove(&id(device));
            }
            Err(err) => {
                if tries == 0 {
                    self.log(id(device), &format!("not connected: {err}"));
                }
                // Paging takes the radio for seconds; Wi-Fi shares it.
                let pause = Duration::from_secs((2 << tries.min(5)).min(MAX_PAUSE));
                self.failed.borrow_mut().insert(id(device), Failed { times: tries.saturating_add(1), until: Instant::now() + pause });
            }
        }
    }

    /// Makes TrouBLE's pairings and the connections match the list.
    fn tidy(&self) {
        let devices = self.devices.borrow();
        let keys: BTreeMap<[u8; 6], [u8; 16]> = devices.iter().filter(|d| d.classic()).map(|d| (d.address, d.ltk)).collect();
        let gone: Vec<[u8; 6]> = {
            let mut classic = self.classic.borrow_mut();
            let pairing = classic.pairing.as_ref().map(|p| p.address);
            let gone = classic.links.keys().filter(|a| !keys.contains_key(*a) && Some(**a) != pairing).copied().collect();
            classic.keys = keys;
            gone
        };
        for address in &gone {
            classic::disconnect(self.classic, address);
        }
        let known: Vec<Identity> = self.stack.with_bond_information(|bonds| bonds.iter().map(|b| b.identity).collect());
        for identity in &known {
            if !devices.iter().any(|d| id(d) == id_of(identity)) {
                let _ = self.stack.remove_bond_information(*identity);
            }
        }
        for device in devices.iter().filter(|d| !d.classic() && !known.iter().any(|identity| id(d) == id_of(identity))) {
            let _ = self.stack.add_bond_information(bond(device));
        }
        self.failed.borrow_mut().retain(|failed, _| devices.iter().any(|d| id(d) == *failed));
        let mut links = self.links.borrow_mut();
        links.retain(|(link, conn)| {
            let keep = devices.iter().any(|d| id(d) == *link);
            if !keep {
                conn.disconnect();
            }
            keep
        });
        drop(links);
        self.report();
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
                    // A forgotten controller lets go of what it held.
                    if let Ok(device) = self.numbered(number) {
                        self.hid_end(&device.address);
                        self.le_hid_end(id(&device));
                    }
                    let devices = store::without(&self.devices.borrow(), number)?;
                    self.save(devices)?;
                    self.renumber();
                    Ok(())
                }
                Request::Scan(seconds) => {
                    self.seen.clear();
                    pair::scan(self.stack, Duration::from_secs(seconds), || false).await?;
                    self.seen.lines().into_iter().for_each(|line| self.owner.say(line));
                    Ok(())
                }
                Request::Inquiry(seconds) => {
                    let found = classic::inquiry(self.classic, seconds).await.map_err(|err| err.to_string())?;
                    found.values().for_each(|device| self.owner.say(classic::line(device)));
                    self.owner.say(format!("inquiry: {} devices", found.len()));
                    Ok(())
                }
                Request::Pair => self.pair().await,
                Request::L2cap { number, psm, times, bytes } => self.l2cap_test(number, psm, times, bytes).await,
                Request::Records(number) => self.records(number).await,
                Request::Audio(Some(number)) => {
                    if let Ok(device) = self.numbered(number) {
                        self.quiet.borrow_mut().remove(&device.address);
                    }
                    self.audio_on(number).await
                }
                Request::Connect(number) => self.connect_request(number).await,
                Request::Disconnect(number) => self.disconnect_request(number).await,
                Request::Audio(None) => {
                    let number = self.playing.borrow().as_ref().map(|(n, _)| *n);
                    if let Some(device) = number.and_then(|n| self.numbered(n).ok()) {
                        self.quiet.borrow_mut().insert(device.address);
                    }
                    let line = if self.audio_off().await { "audio: stopped" } else { "audio: nothing plays" };
                    self.owner.say(line.into());
                    Ok(())
                }
                Request::Choose(_) => Err("nothing to choose".into()),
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
        self.owner.done(result);
    }

    async fn pair(&self) -> Result<(), String> {
        // Before the user does anything: can the key be stored at all?
        self.load()?;
        if self.devices.borrow().len() >= store::MAX_DEVICES {
            return Err(format!("{} devices are paired already; forget one first", store::MAX_DEVICES));
        }
        let chosen = match pair::choose(self.stack, self.seen, self.owner, self.classic).await? {
            Chosen::Le(chosen) => chosen,
            Chosen::Classic(found) => return self.pair_classic(found).await,
        };
        // A device that is in the list and wants to be paired again: with the
        // old key it would only be encrypted.
        let old = self.stack.with_bond_information(|bonds| bonds.iter().map(|b| b.identity).find(|i| i.match_address(&chosen.address)));
        if let Some(identity) = old {
            let _ = self.stack.remove_bond_information(identity);
        }
        let (device, conn) = pair::pair(self.stack, &chosen, self.owner).await?;
        let mut devices = self.owner.load().map_err(|err| err.to_string())?;
        store::add(&mut devices, device.clone());
        // From here on it may not change its key.
        conn.set_bondable(false).map_err(|err| format!("cannot keep the connection: {err:?}"))?;
        self.links.borrow_mut().retain(|(link, _)| *link != id(&device));
        self.save(devices)?;
        self.log(id(&device), "paired");
        self.link(&device, conn);
        Ok(())
    }

    /// The services a paired classic device offers, from its SDP records
    /// (#1497 step 5). SDP needs no encryption.
    async fn records(&self, number: usize) -> Result<(), String> {
        self.load()?;
        let device = self.devices.borrow().get(number.wrapping_sub(1)).cloned().ok_or("there is no paired device with this number")?;
        if !device.classic() {
            return Err("this is not a classic device".into());
        }
        classic::connect(self.classic, device.address, 1).await?;
        let records = sdp::read(self.classic, device.address).await?;
        for (i, record) in records.iter().enumerate() {
            self.owner.say(format!("service {}: {}", i + 1, sdp::describe(record)));
        }
        self.owner.say(format!("services: {}", records.len()));
        Ok(())
    }

    /// Opens and closes L2CAP channels to a paired classic device (#1497
    /// step 4), and counts what is left: no channel may leak.
    async fn l2cap_test(&self, number: usize, psm: u16, times: u32, bytes: usize) -> Result<(), String> {
        self.load()?;
        let device = self.devices.borrow().get(number.wrapping_sub(1)).cloned().ok_or("there is no paired device with this number")?;
        if !device.classic() {
            return Err("this is not a classic device".into());
        }
        classic::connect(self.classic, device.address, 1).await?;
        classic::secure(self.classic, device.address, std::time::Duration::from_secs(10)).await?;
        let echo: Vec<u8> = (0..40u8).collect();
        if l2cap::echo(self.classic, device.address, &echo).await? != echo {
            return Err("the echo came back changed".into());
        }
        let (mut mtu, mut moved) = (0, 0);
        for round in 1..=times {
            let fail = |err: String| format!("round {round}: {err}");
            let local = l2cap::open(self.classic, device.address, psm).await.map_err(fail)?;
            mtu = l2cap::their_mtu(self.classic, local);
            if bytes > 0 {
                let data: Vec<u8> = (0..bytes).map(|i| (i * 7 + round as usize) as u8).collect();
                // The echo comes back in the same pieces: they must fit both ways.
                for piece in data.chunks(mtu.min(l2cap::MTU) as usize) {
                    l2cap::send(self.classic, local, piece).map_err(fail)?;
                }
                let mut back = Vec::new();
                while back.len() < data.len() {
                    back.extend(l2cap::receive(self.classic, local, std::time::Duration::from_secs(5)).await.map_err(fail)?);
                }
                if back != data {
                    return Err(fail("the data came back changed".into()));
                }
                moved += bytes;
            }
            l2cap::close(self.classic, local).await.map_err(fail)?;
        }
        let left = self.classic.borrow().l2cap.channels.len();
        self.owner.say(format!(
            "l2cap: psm 0x{psm:04x}, {times} of {times} opened and closed, their MTU {mtu}, {moved} bytes back, {left} channels left, echo {} bytes back",
            echo.len()
        ));
        Ok(())
    }

    /// Pairs a classic device (#1497 step 3): Secure Simple Pairing, Just
    /// Works for headphones, numbers compared by the user for a device with
    /// a display. Stores the link key; the link stays.
    async fn pair_classic(&self, found: classic::Found) -> Result<(), String> {
        // Paired already: the pairing makes a new key, on a new link.
        if self.classic.borrow().links.contains_key(&found.address) {
            self.classic.borrow_mut().keys.remove(&found.address);
            classic::disconnect(self.classic, &found.address);
            self.until(Duration::from_secs(2), || !self.classic.borrow().links.contains_key(&found.address)).await;
        }
        let owner = self.owner;
        let compare = move |value: u32| async move {
            owner.say(format!("confirm {value:06}"));
            owner.say("choose".into());
            let choice = poll_fn(|_| owner.choice().map_or(Poll::Pending, Poll::Ready));
            matches!(with_timeout(Duration::from_secs(60), choice).await, Ok(1))
        };
        let paired = classic::pair(self.classic, found.address, found.scan_mode, compare).await?;
        let device = Device {
            kind: store::BREDR,
            address: found.address,
            ltk: paired.key,
            irk: None,
            passkey: paired.compared,
            appearance: 0,
            class: found.class,
            name: crate::hci::printable(found.name.as_deref().unwrap_or("").as_bytes()),
        };
        let mut devices = self.owner.load().map_err(|err| err.to_string())?;
        store::add(&mut devices, device.clone());
        self.save(devices)?;
        self.log(id(&device), "paired");
        Ok(())
    }
}
