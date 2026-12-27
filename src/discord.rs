use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use crate::log;

const ROBLOX_APPLICATION: &str = "363445589247131668";
const RETRY: Duration = Duration::from_secs(15);
const TIMEOUT: Duration = Duration::from_secs(5);
const LARGEST_REPLY: usize = 1 << 20;
const LONGEST_TEXT: usize = 128;
const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;

enum Event {
    Playing(i64),
    Idle,
}

static EVENTS: OnceLock<Sender<Event>> = OnceLock::new();

pub fn start() {
    if !crate::launcher::live().discord {
        return;
    }
    let (sender, receiver) = mpsc::channel();
    if EVENTS.set(sender).is_err() {
        return;
    }
    std::thread::spawn(move || {
        let mut activity = idle(now());
        let mut connection: Option<UnixStream> = None;
        loop {
            if connection.is_none() {
                connection = connect().ok();
                if connection.is_some() {
                    log!("discord: connected");
                }
            }
            if connection.as_mut().is_some_and(|discord| show(discord, &activity).is_err()) {
                connection = None;
            }
            match receiver.recv_timeout(RETRY) {
                Ok(Event::Playing(place)) => activity = playing(place, now()),
                Ok(Event::Idle) => activity = idle(now()),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
}

pub fn joined(place: i64) {
    if let Some(events) = EVENTS.get() {
        let _ = events.send(Event::Playing(place));
    }
}

pub fn left() {
    if let Some(events) = EVENTS.get() {
        let _ = events.send(Event::Idle);
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn sockets() -> impl Iterator<Item = PathBuf> {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(|| PathBuf::from("/tmp"), PathBuf::from);
    ["", "app/com.discordapp.Discord", "snap.discord", "app/dev.vencord.Vesktop"].into_iter().flat_map(move |folder| {
        let folder = base.join(folder);
        (0..10).map(move |number| folder.join(format!("discord-ipc-{number}")))
    })
}

fn connect() -> Result<UnixStream> {
    let mut discord = sockets().find_map(|path| UnixStream::connect(path).ok()).context("Discord is not running")?;
    discord.set_read_timeout(Some(TIMEOUT))?;
    discord.set_write_timeout(Some(TIMEOUT))?;
    exchange(&mut discord, HANDSHAKE, &json!({ "v": 1, "client_id": ROBLOX_APPLICATION }))?;
    Ok(discord)
}

fn exchange(discord: &mut UnixStream, operation: u32, message: &Value) -> Result<Value> {
    let message = message.to_string();
    let mut packet = operation.to_le_bytes().to_vec();
    packet.extend((message.len() as u32).to_le_bytes());
    packet.extend(message.as_bytes());
    discord.write_all(&packet)?;
    let mut header = [0; 8];
    discord.read_exact(&mut header)?;
    let [operation, length] = [0, 4].map(|at| u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]));
    ensure!(operation == FRAME && length as usize <= LARGEST_REPLY, "Discord closed the connection");
    let mut reply = vec![0; length as usize];
    discord.read_exact(&mut reply)?;
    Ok(serde_json::from_slice(&reply)?)
}

fn show(discord: &mut UnixStream, activity: &Value) -> Result<()> {
    let message = json!({ "cmd": "SET_ACTIVITY", "nonce": now().to_string(), "args": { "pid": std::process::id(), "activity": activity } });
    exchange(discord, FRAME, &message).map(drop)
}

fn idle(since: u64) -> Value {
    json!({ "details": "In the Roblox app", "timestamps": { "start": since } })
}

struct Game {
    name: String,
    creator: String,
    icon: Option<String>,
}

fn get(url: &str) -> Result<Value> {
    Ok(serde_json::from_str(&crate::update::agent(TIMEOUT).get(url).call()?.into_body().read_to_string()?)?)
}

fn game(place: i64) -> Result<Game> {
    let universe = get(&format!("https://apis.roblox.com/universes/v1/places/{place}/universe"))?["universeId"].as_i64().context("the place has no universe")?;
    let games = get(&format!("https://games.roblox.com/v1/games?universeIds={universe}"))?;
    let details = &games["data"][0];
    let icons = get(&format!("https://thumbnails.roblox.com/v1/games/icons?universeIds={universe}&size=512x512&format=Png&isCircular=false"));
    Ok(Game {
        name: details["name"].as_str().context("the game has no name")?.to_owned(),
        creator: details["creator"]["name"].as_str().unwrap_or_default().to_owned(),
        icon: icons.ok().and_then(|icons| icons["data"][0]["imageUrl"].as_str().map(str::to_owned)),
    })
}

fn playing(place: i64, since: u64) -> Value {
    let found = if place > 0 { game(place).inspect_err(|error| log!("discord: could not look up the game ({error:#})")).ok() } else { None };
    found.map_or_else(|| json!({ "details": "In a game", "timestamps": { "start": since } }), |game| describe(&game, place, since))
}

fn describe(game: &Game, place: i64, since: u64) -> Value {
    let text = |text: &str| text.chars().take(LONGEST_TEXT).collect::<String>();
    let mut activity = json!({
        "details": text(&format!("Playing {}", game.name)),
        "timestamps": { "start": since },
        "buttons": [{ "label": "See game page", "url": format!("https://www.roblox.com/games/{place}") }],
    });
    if !game.creator.is_empty() {
        activity["state"] = text(&format!("by {}", game.creator)).into();
    }
    if let Some(icon) = &game.icon {
        activity["assets"] = json!({ "large_image": icon, "large_text": text(&format!("{} on Tetra", game.name)) });
    }
    activity
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_follow_discords_framing() {
        let (mut ours, mut discord) = UnixStream::pair().unwrap();
        let answering = std::thread::spawn(move || {
            let mut header = [0; 8];
            discord.read_exact(&mut header).unwrap();
            let mut body = vec![0; u32::from_le_bytes(header[4..].try_into().unwrap()) as usize];
            discord.read_exact(&mut body).unwrap();
            discord.write_all(&[1, 0, 0, 0, 2, 0, 0, 0, b'{', b'}']).unwrap();
            (header[0], serde_json::from_slice::<Value>(&body).unwrap())
        });
        let game = Game { name: "é".repeat(200), creator: "someone".into(), icon: None };
        show(&mut ours, &describe(&game, 42, 7)).unwrap();
        let (operation, message) = answering.join().unwrap();
        assert_eq!(operation, 1);
        let activity = &message["args"]["activity"];
        assert_eq!(activity["details"].as_str().unwrap().chars().count(), LONGEST_TEXT);
        assert_eq!(activity["state"], "by someone");
        assert!(activity["assets"].is_null());
    }
}
