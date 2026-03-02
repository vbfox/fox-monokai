use std::path::PathBuf;

use clap::{Parser, Subcommand};
use generatorlib::json_format_colors;
use generatorlib::replacement;

#[derive(Parser)]
#[command(
    name = "fox-monokai-generator",
    about = "Generate Fox Monokai themes for various applications"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Generate the Windows Terminal color scheme
    WindowsTerminal,
    /// Generate the Zed editor theme
    Zed,
    /// Generate all themes
    All,
    /// Apply variable-driven replacements to JSONC files
    Replace {
        /// Path to the replacements JSON file
        file: std::path::PathBuf,
        /// Write changes to disk instead of printing a diff
        #[arg(long)]
        write: bool,
    },
}

fn main() {
    let cli = Cli::parse();

    match cli.command {
        Command::WindowsTerminal => {
            generate_windows_terminal();
        }
        Command::Zed => {
            generate_zed();
        }
        Command::All => {
            generate_windows_terminal();
            generate_zed();
        }
        Command::Replace { file, write } => {
            if let Err(e) = replacement::run_replace(&file, write) {
                eprintln!("Error: {}", e);
                std::process::exit(1);
            }
        }
    }
}

fn generate_windows_terminal() {
    println!("Generating Windows Terminal theme...");
}

fn generate_zed() {
    println!("Formatting colors in Zed theme...");

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .expect("generator crate should have a parent directory");

    let input_path = repo_root
        .join("fox-monokai-zed")
        .join("themes")
        .join("FoxMonokai.json");

    let output_path = input_path.clone();

    match json_format_colors::format_colors_in_jsonc_file(&input_path, &output_path) {
        Ok(count) => {
            if count == 0 {
                println!("  All colors already normalized, no changes made.");
            } else {
                println!(
                    "  Reformatted {} color value(s) in {}.",
                    count,
                    input_path.display()
                );
            }
        }
        Err(e) => {
            eprintln!("Error formatting colors: {}", e);
            std::process::exit(1);
        }
    }
}
