//! The app's voice rooms ("Salas de voz", client/src/voice): rooms anyone signed in can
//! create and talk in, on the server's /voice socket beside the relay.

pub mod devices;
pub mod level;
pub mod mic;
pub mod playback;
pub mod prefs;
pub mod protocol;
pub mod resample;
pub mod session;
pub mod tones;
