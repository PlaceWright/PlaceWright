//! `placewright-server <command>`: the headless server executable.
//!
//! It takes its role from a command. `place` runs one game server for one place
//! file, with no window and no renderer, until it is stopped or a limit given for
//! checks is reached. The other commands of the server executable come with later
//! slices.
//!
//! Arguments are parsed by hand, as the other executables' are.

mod place;

use std::process::ExitCode;

const USAGE: &str = "usage: placewright-server <command> [arguments]

commands:
  place <place> [--listen <address>] [--ticket-key <hex>] [--game-id N]
        [--place-id N] [--server-id N] [--save <folder>]
        [--server-script <file.luau>]... [--steps N] [--seconds S]
                       run one game server for a place file, with no client
                       needed, until stopped (Ctrl+C) or a limit is reached
  help                 print this text

place:
  <place>              a place file, .rbxl or .rbxlx
  --listen <address>   where clients connect (default local:<server id>). Only
                       local: addresses, reachable from this process alone, can
                       be listened on until the network transport is built
  --ticket-key <hex>   the coordinator's public key for join tickets, 64 hex
                       digits. Without one no ticket is admitted
  --game-id N, --place-id N, --server-id N
                       the ids the coordinator gave this server (default 0, 0, 0)
  --save <folder>      keep the game's saved data in this folder instead of the
                       user's own application data folder
  --server-script <file>
                       run this script on the server once the place's own
                       scripts have started
  --steps N            stop after N simulation steps, 60 to a second
  --seconds S          stop after S seconds on the machine's clock";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = args.split_first() else {
        eprintln!("placewright-server: no command given\n\n{USAGE}");
        return ExitCode::from(2);
    };
    let result = match command.as_str() {
        "place" => match place::parse(rest) {
            Ok(options) => place::run(&options),
            Err(error) => {
                eprintln!("placewright-server: {error}\n\n{USAGE}");
                return ExitCode::from(2);
            }
        },
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        "--version" | "-V" => {
            println!("placewright-server {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => {
            eprintln!("placewright-server: unknown command `{other}`\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("placewright-server: {error}");
            ExitCode::from(1)
        }
    }
}
