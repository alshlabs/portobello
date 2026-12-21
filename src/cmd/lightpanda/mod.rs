#[cfg(not(target_os = "windows"))]
mod cmd;
mod main;
#[cfg(not(target_os = "windows"))]
mod release;

pub use self::main::LightpandaCommand;
pub use self::main::is_installed;
pub use self::main::main;
pub use self::main::update;
