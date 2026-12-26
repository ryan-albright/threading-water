use std::{
    env::{self, var},
    error::Error,
    io,
    net::TcpListener,
    process,
    sync::atomic::{AtomicBool, Ordering},
    sync::{Arc, Mutex},
    thread::{self, sleep},
    time::Duration,
};

use server::{Store, ThreadPool, handle_connection};

static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn handler(_signum: i32) {
    SHUTDOWN_REQUESTED.store(true, Ordering::Relaxed);
}

unsafe extern "C" {
    fn signal(signum: i32, handler: extern "C" fn(i32)) -> usize;
}

fn main() {
    let port_number: u16 = match var("SERVER_PORT") {
        Ok(p) => match str::parse(&p) {
            Ok(s) => s,
            Err(_) => {
                eprintln!("SERVER_PORT is not valid: {p}");
                process::exit(1)
            }
        },
        Err(env::VarError::NotPresent) => 7878,
        Err(env::VarError::NotUnicode(bad_port)) => {
            eprintln!("SERVER_PORT is not valid Unicode: {:?}", bad_port);
            process::exit(1)
        }
    };

    let port = format!("127.0.0.1:{port_number}");

    let listener = match TcpListener::bind(&port) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Unable to bind at {port} {e}");
            process::exit(1)
        }
    };

    match listener.local_addr() {
        Ok(address) => println!("Listening on {}", address),
        Err(e) => {
            eprintln!("Unable to retrive address: {e}");
            process::exit(1)
        }
    };

    let mut pool = match ThreadPool::build(4) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            let mut next_error = e.source();
            while let Some(new_error) = next_error {
                eprintln!("{new_error}");
                next_error = new_error.source()
            }
            process::exit(1)
        }
    };

    // optional for linux systems
    if let Err(e) = listener.set_nonblocking(true) {
        eprintln!("Failed to set non-blocking: {e}");
        process::exit(1)
    }

    // linux values
    const SIGINT: i32 = 2;
    const SIGTERM: i32 = 15;
    const SIG_ERR: usize = usize::MAX;
    for sig in [SIGINT, SIGTERM] {
        let previous = unsafe { signal(sig, handler) };
        if previous == SIG_ERR {
            let recent_err = io::Error::last_os_error();
            eprintln!("Failed to install handler for signal {sig}: {recent_err}");
            process::exit(1)
        }
    }

    thread::spawn(|| {
        let lines = io::stdin().lines();
        for line in lines {
            match line {
                Ok(l) => {
                    if l.trim() == "q" {
                        SHUTDOWN_REQUESTED.store(true, Ordering::Relaxed)
                    };
                }
                Err(_) => {
                    SHUTDOWN_REQUESTED.store(true, Ordering::Relaxed);
                }
            }
        }
        SHUTDOWN_REQUESTED.store(true, Ordering::Relaxed);
    });

    let store = Arc::new(Mutex::new(Store::new()));

    while !SHUTDOWN_REQUESTED.load(Ordering::Relaxed) {
        let store_clone = store.clone();
        match listener.accept() {
            Ok((socket, _)) => {
                if let Err(e) = pool.execute(|| handle_connection(socket, store_clone)) {
                    eprintln!("Failed to execute {e}");
                    break;
                }
            }
            Err(e) => {
                if e.kind() == io::ErrorKind::WouldBlock {
                    sleep(Duration::from_millis(50));
                } else {
                    eprintln!("Encountered error: {e}");
                }
            }
        }
    }

    println!("Shutting down...");
    let report = pool.shutdown_timeout(Duration::from_secs(2));
    for (id, msg) in &report.panicked_workers {
        eprintln!("worker {id} panicked during shutdown: {msg}");
    }

    for id in &report.timed_out_workers {
        eprintln!("worker {id} timed out; job abandoned");
    }
    println!("Shutdown complete.");
    if !report.timed_out_workers.is_empty() || !report.panicked_workers.is_empty() {
        process::exit(1)
    }
}
