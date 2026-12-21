mod tui;
mod web;

pub use self::tui::TuiCommand;
pub use self::tui::main as tui_main;
pub use self::web::WebCommand;
pub use self::web::main as web_main;
