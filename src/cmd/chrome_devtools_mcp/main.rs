use clap::Parser;

#[derive(Debug, Parser)]
pub struct ChromeDevtoolsMcpCommand {
  #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
  args: Vec<String>,
}

pub fn main(_args: &ChromeDevtoolsMcpCommand) -> anyhow::Result<()> {
  todo!()
}
