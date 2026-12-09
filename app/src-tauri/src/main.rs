#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // Elevated helper mode (started through UAC by the app itself): compact a VHDX and exit.
    if args.get(1).map(String::as_str) == Some("--elevated-compact") {
        std::process::exit(devres_lib::elevated::run_compact(&args[2..]));
    }
    if args.get(1).map(String::as_str) == Some("--elevated-prefetch") {
        std::process::exit(devres_lib::elevated::run_prefetch(&args[2..]));
    }
    devres_lib::run()
}
