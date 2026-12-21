#[cfg(target_os = "linux")]
mod install;
mod main;
#[cfg(target_os = "linux")]
mod pairing;
#[cfg(target_os = "linux")]
mod proxy;
#[cfg(target_os = "linux")]
mod serve;

pub use self::main::OrcaCommand;
pub use self::main::is_installed;
pub use self::main::main;
pub use self::main::update;
