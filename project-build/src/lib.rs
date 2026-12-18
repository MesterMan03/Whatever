//! Export services shared by the editor and wmod.
mod android;
mod build;
mod ios;
mod kits;
pub mod microsoft_store;
mod mobile;
mod web;
mod xbox;
pub use build::{build_game, prepare_player, prepare_player_for};
