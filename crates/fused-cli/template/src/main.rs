// Release builds open without a console window on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
include!(concat!(env!("OUT_DIR"), "/fused.rs"));

fn main() -> Result<(), fused::prelude::WindowError> {
    fused::prelude::run("{{name}}", (480, 360), app())
}
