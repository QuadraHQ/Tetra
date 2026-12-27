use std::ffi::c_int;
use std::time::Duration;

use crate::log;

const PINNING_CHECKS: [Duration; 3] = [Duration::ZERO, Duration::from_secs(1), Duration::from_secs(8)];

type Request = unsafe extern "C" fn() -> c_int;

struct Client {
    library: libloading::Library,
}

impl Client {
    fn open() -> Option<Self> {
        let library = unsafe { libloading::Library::new("libgamemode.so.0") }.ok()?;
        Some(Self { library })
    }

    fn call(&self, name: &[u8]) -> bool {
        unsafe { self.library.get::<Request>(name) }.is_ok_and(|request| unsafe { request() } == 0)
    }
}

fn usable_processors() -> usize {
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    let process = unsafe { libc::getpid() };
    if unsafe { libc::sched_getaffinity(process, std::mem::size_of::<libc::cpu_set_t>(), &mut set) } != 0 {
        return 0;
    }
    unsafe { libc::CPU_COUNT(&set) as usize }
}

fn hold_session() {
    let Some(client) = Client::open() else {
        log!("gamemode: not installed");
        return;
    };
    let before = usable_processors();
    if !client.call(b"real_gamemode_request_start") {
        log!("gamemode: the request was refused");
        return;
    }
    log!("gamemode: performance session started");
    for delay in PINNING_CHECKS {
        std::thread::sleep(delay);
        let after = usable_processors();
        if after < before {
            client.call(b"real_gamemode_request_end");
            log!("gamemode: session ended because it limited Roblox to {after} of {before} processors; set pin_cores=no in gamemode.ini to keep it");
            return;
        }
    }
    std::mem::forget(client);
}

pub fn start() {
    if !crate::launcher::live().gamemode {
        return;
    }
    if let Err(error) = std::thread::Builder::new().name("GameMode".into()).spawn(hold_session) {
        log!("gamemode: {error}");
    }
}
