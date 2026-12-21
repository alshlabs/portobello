mod cmd;
mod main;

pub use self::main::ChromeDevtoolsMcpCommand;
pub(crate) use self::main::PACKAGE;
pub(crate) use self::main::install;
pub use self::main::is_installed;
pub use self::main::main;
pub(crate) use self::main::package_dir;
pub use self::main::update;
