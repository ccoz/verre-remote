#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

mod app;
mod bridge;
mod hosts;
mod i18n;
mod markdown;
mod theme;
mod ui;

#[cfg(test)]
mod tests;

use cpui_desktop::{Acquired, SingleInstance};

use crate::{
    app::{main_window_options, VerreRemoteApp},
    hosts::ConfigStore,
    i18n::install_translations,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    install_translations();

    let initial_pair_link = std::env::args()
        .skip(1)
        .find(|arg| arg.starts_with("http://") || arg.starts_with("https://"));

    let single_instance = match SingleInstance::acquire("io.verre.remote") {
        Ok(Acquired::Held(instance)) => Some(instance),
        Ok(Acquired::Forwarded) => return Ok(()),
        Err(_) => None,
    };

    let store = ConfigStore::load_default();
    let app = VerreRemoteApp::new(store, single_instance, initial_pair_link)?;
    cpui::run(main_window_options(), app)?;
    Ok(())
}
