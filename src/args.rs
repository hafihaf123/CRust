use clap::Parser;

#[derive(Parser)]
#[command(version, about, long_about = None)]
pub struct Cli {
    pub filename: Vec<String>,
    #[arg(short, long)]
    pub output: Option<String>,
    #[arg(short, long)]
    pub debug: Option<String>,
    #[arg(last = true, allow_hyphen_values = true)]
    pub extra_args: Vec<String>,
}
