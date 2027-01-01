//! A server with the pretend XL of the tests, for trying out programs that talk to Firewalker. Presets go through the
//! same code as with a real pedal, so they can be exported and imported. `--simulate` cannot do that.
//!
//! On another address, a test can change the pedal behind the program's back, pull the cable, or cut the phones off.
//!
//! Only this computer can reach them, and nothing here looks for a real pedal. There is no tuner, no tracks, no Wi-Fi
//! and no updates.

#[expect(dead_code, reason = "the tests of the USB side use the rest")]
#[path = "../../tests/fake/mod.rs"]
mod fake;
mod phones;
mod scenes;
mod stage;

use std::net::SocketAddr;
use std::process::ExitCode;

use tokio::net::TcpListener;

use scenes::controls;
use stage::Stage;

/// Not the one that Firewalker uses itself, so that both can run.
const PORT: u16 = 8089;

#[tokio::main]
async fn main() -> ExitCode {
    let asked: Result<Vec<u16>, _> = std::env::args().skip(1).map(|port| port.parse()).collect();
    let (port, controls_port) = match asked.as_deref() {
        Ok([]) => (PORT, 0),
        Ok([port]) => (*port, 0),
        Ok([port, controls]) => (*port, *controls),
        _ => {
            eprintln!(
                "Usage: pretend_xl [PORT [CONTROLS]]. Without a port it is {PORT}. The controls are on any free port \
                 unless you say which, and 0 is any free one for both."
            );
            return ExitCode::from(2);
        }
    };
    let (Some((listener, address)), Some((for_controls, controls_address))) =
        (opened(port).await, opened(controls_port).await)
    else {
        return ExitCode::FAILURE;
    };
    let stage = Stage::new("server").await;
    println!("Ready at http://{address}, with a pretend pedal. Press Ctrl+C to stop.");
    println!("Its controls are at http://{controls_address}.");
    let served = axum::serve(for_controls, controls(stage.clone()));
    let ended = tokio::select! {
        () = stage.phones.let_in(&listener) => ExitCode::SUCCESS,
        _ = served => ExitCode::SUCCESS,
        () = asked_to_stop() => ExitCode::SUCCESS,
        () = stage.broken() => {
            eprintln!("The part that talks to the pretend pedal has stopped. The reason is above.");
            ExitCode::FAILURE
        }
    };
    stage.stop().await;
    ended
}

/// Listen on a port of this computer, or say why not.
async fn opened(port: u16) -> Option<(TcpListener, SocketAddr)> {
    match TcpListener::bind(("127.0.0.1", port)).await {
        Ok(listener) => {
            let address = listener.local_addr().expect("it was just opened");
            Some((listener, address))
        }
        Err(error) => {
            eprintln!("Could not listen on port {port}: {error}");
            None
        }
    }
}

/// Wait for Ctrl+C, or for another program to end this one.
async fn asked_to_stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut ended) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = ended.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

#[cfg(test)]
mod tests;
