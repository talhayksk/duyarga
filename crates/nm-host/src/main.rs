//! `duyarga-nm-host` - browser native-messaging bridge for module D
//! (architecture 5.8, 13.4). stdout carries native-messaging protocol frames
//! only; diagnostics go to stderr.
//!
//! Data directory: `--data-dir <path>`, `DUYARGA_DATA_DIR`, or the platform
//! default matching the Duyarga app data directory.

#![forbid(unsafe_code)]

use duyarga_nm_host::bridge::Bridge;
use duyarga_nm_host::host::{resolve_data_dir, run_host};
use std::io::{BufReader, Write};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data_dir = match resolve_data_dir(&args) {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("duyarga-nm-host: {err}");
            std::process::exit(2);
        }
    };
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let input = BufReader::new(stdin.lock());
    let output = stdout.lock();
    let mut bridge = Bridge::production(&data_dir);
    let mut log = std::io::stderr();
    if let Err(err) = run_host(input, output, &mut bridge, &mut log) {
        let _ = writeln!(log, "duyarga-nm-host: {err}");
        std::process::exit(1);
    }
}
