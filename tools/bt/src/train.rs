//! Driving a LEGO train hub ([`lego`]) for btd's requests `hubs` and `train`.
//!
//! `train` finds the hub whose light flashes, connects it and holds it until
//! whoever asked closes `control`; then the motors brake and the connection
//! ends. Meanwhile `speed`, `stop` and `battery` drive it. Nothing is said
//! about the hub but its kind: no name, no address.

use std::cell::Cell;
use std::future::poll_fn;
use std::task::Poll;

use embassy_futures::select::{select, select3, Either, Either3};
use embassy_time::{with_timeout, Duration, Timer};
use trouble_host::prelude::*;

use crate::host::{Chip, Pool};
use crate::lego::{self, Message, Motors};
use crate::pair::{self, Client, Seen};
use crate::request::Request;
use crate::session::Owner;

/// How long `train` looks for a hub.
const FIND: Duration = Duration::from_secs(10);
/// How long the hub may take to say what is plugged in.
const LISTEN: Duration = Duration::from_millis(1500);
/// Time for the brake to be sent before the connection ends.
const GOODBYE: Duration = Duration::from_millis(300);
const NO_HUB: &str = "no LEGO train hub found: press the button on the hub so that its light flashes";

/// The hubs nearby, strongest first: `hub <number> <kind> rssi <dBm>`.
pub async fn hubs<'r>(stack: &Stack<'r, Chip<'r>, Pool>, seen: &Seen, owner: &dyn Owner, seconds: u64) -> Result<Vec<String>, String> {
    seen.clear();
    pair::scan(stack, Duration::from_secs(seconds), || owner.cancelled()).await?;
    let hubs = seen.hubs();
    let mut lines: Vec<String> = hubs.iter().enumerate().map(|(i, (_, kind, rssi))| format!("hub {} {kind} rssi {rssi}", i + 1)).collect();
    lines.push(format!("hubs: {}", hubs.len()));
    Ok(lines)
}

/// Connects the hub and drives it until the request is cancelled. Ends with
/// an error if the hub goes away.
pub async fn drive<'r>(stack: &Stack<'r, Chip<'r>, Pool>, seen: &Seen, owner: &dyn Owner) -> Result<(), String> {
    seen.clear();
    pair::scan(stack, FIND, || !seen.hubs().is_empty() || owner.cancelled()).await?;
    if owner.cancelled() {
        return Ok(());
    }
    let (address, kind, _) = seen.hubs().into_iter().next().ok_or(NO_HUB)?;
    owner.say(format!("hub {kind}"));
    // Until `ready`, whoever asked may go away at once; after it the motors
    // brake first.
    let ready = Cell::new(false);
    let gone = poll_fn(|_| if owner.cancelled() && !ready.get() { Poll::Ready(()) } else { Poll::Pending });
    let conn = match select(pair::connect(stack, address), gone).await {
        Either::First(conn) => conn.map_err(|_| "the hub does not answer; press its button again".to_string())?,
        Either::Second(()) => return Ok(()),
    };
    let gone = poll_fn(|_| if owner.cancelled() && !ready.get() { Poll::Ready(()) } else { Poll::Pending });
    let work = async {
        let client = Client::new(stack, &conn).await.map_err(|err| format!("cannot talk to the hub: {err:?}"))?;
        let events = async {
            loop {
                match conn.next().await {
                    ConnectionEvent::Disconnected { .. } => return,
                    ConnectionEvent::RequestConnectionParams(wish) => pair::agree(stack, wish).await,
                    _ => {}
                }
            }
        };
        match select3(client.task(), events, run(&client, owner, &ready)).await {
            Either3::First(_) | Either3::Second(()) => Err("the hub ended the connection".to_string()),
            Either3::Third(result) => result,
        }
    };
    let result = match select(work, gone).await {
        Either::First(result) => result,
        Either::Second(()) => Ok(()),
    };
    conn.disconnect();
    let _ = with_timeout(Duration::from_secs(1), async {
        while !matches!(conn.next().await, ConnectionEvent::Disconnected { .. }) {}
    })
    .await;
    result
}

async fn run(client: &Client<'_, '_>, owner: &dyn Owner, ready: &Cell<bool>) -> Result<(), String> {
    let services = client.services_by_uuid(&Uuid::from(lego::SERVICE)).await.map_err(|err| format!("cannot ask the hub: {err:?}"))?;
    let service = services.first().ok_or("this is no LEGO hub: it has no LEGO Hub Service")?;
    let value: Characteristic<[u8]> = client
        .characteristic_by_uuid(service, &Uuid::from(lego::CHARACTERISTIC))
        .await
        .map_err(|err| format!("the hub has no LEGO Hub Characteristic: {err:?}"))?;
    // Listen before the hub is asked to talk: it says what is plugged in at
    // once, and TrouBLE's subscribe() would only listen after asking.
    let mut heard = client.listen(&value).map_err(|err| format!("the hub does not talk: {err:?}"))?;
    let cccd = value.cccd_handle.ok_or("the hub does not talk: it cannot notify")?;
    client.write_handle(cccd, &[1, 0]).await.map_err(|err| format!("the hub does not talk: {err:?}"))?;
    let value = &value;
    let send = |message: &[u8]| {
        let message = message.to_vec();
        async move { client.write_characteristic_without_response(value, &message).await.map_err(|err| format!("cannot send to the hub: {err:?}")) }
    };
    let mut motors = Motors::default();
    let hear = |data: &[u8], motors: &mut Motors| match lego::parse(data) {
        Some(Message::Battery(percent)) => owner.say(format!("battery {percent} %")),
        Some(Message::Error { command, code }) => owner.say(format!("hub error {code} for command {command:#04x}")),
        Some(message) => {
            if let Some(line) = motors.update(&message) {
                owner.say(line);
            }
        }
        None => {}
    };
    // After the connection the hub tells what is plugged in.
    send(&lego::BATTERY_REQUEST).await?;
    let _ = with_timeout(LISTEN, async {
        loop {
            let note = heard.next().await;
            hear(note.as_ref(), &mut motors);
        }
    })
    .await;
    if motors.is_empty() {
        owner.say("no motor reported: port A is driven".into());
    }
    ready.set(true);
    owner.say("ready".into());
    loop {
        let command = poll_fn(|_| match owner.command() {
            Some(command) => Poll::Ready(Some(command)),
            None if owner.cancelled() => Poll::Ready(None),
            None => Poll::Pending,
        });
        match select(heard.next(), command).await {
            Either::First(note) => hear(note.as_ref(), &mut motors),
            Either::Second(Some(Request::Speed(speed))) => {
                for port in motors.ports() {
                    send(&lego::power(port, speed)).await?;
                }
                owner.say(format!("speed {speed}"));
            }
            Either::Second(Some(Request::Battery)) => send(&lego::BATTERY_REQUEST).await?,
            Either::Second(Some(_)) => {
                for port in motors.ports() {
                    send(&lego::brake(port)).await?;
                }
                owner.say("stopped".into());
            }
            Either::Second(None) => {
                for port in motors.ports() {
                    send(&lego::brake(port)).await?;
                }
                Timer::after(GOODBYE).await;
                return Ok(());
            }
        }
    }
}
