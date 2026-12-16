pub mod config;
pub mod docker;
pub mod interaction;
pub mod workflow;

use std::env;
use std::error::Error;
use std::process::exit;
use std::time::Instant;

use crate::interaction::{cli, progress};
use crate::workflow::management::WorkflowManagement;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();

    if !args.is_empty() {
        match args[0].to_lowercase().as_str() {
            "help" | "--help" | "-h" => print_help(),
            "start" => {
                let main_config_handler = config::config_handler::initialize_main_config()?;
                let mut workflow_management = WorkflowManagement::new(
                    main_config_handler.data().specific(),
                    "unix:///var/run/docker.sock".to_string(),
                    main_config_handler.data(),
                )?;

                let mut had_error = false;
                for (file_name, workflow_config) in workflow_management.configs() {
                    let mut workflow = workflow_config.data();
                    let workflow_name = workflow.name();
                    let image = workflow.docker().image();
                    let started_at = Instant::now();

                    progress::print_workflow_header(&workflow_name, &file_name, &image);
                    match workflow_management.run_workflow(workflow).await {
                        Ok(()) => progress::print_workflow_ok(&workflow_name, started_at.elapsed()),
                        Err(err) => {
                            progress::print_workflow_err(
                                &workflow_name,
                                &err.to_string(),
                                started_at.elapsed(),
                            );
                            had_error = true;
                        }
                    }
                }

                if had_error {
                    exit(1);
                }
            }
            "workflow" => {
                if args.len() < 2 {
                    eprintln!("Missing workflow subcommand. Expected: add, remove, list");
                    exit(1);
                }

                match args[1].to_lowercase().as_str() {
                    "add" => {
                        cli::add_workflow()?;
                    }
                    "remove" => {
                        // TODO
                        eprintln!("'workflow remove' is not implemented yet.");
                        exit(1);
                    }
                    "list" => {
                        // TODO
                        eprintln!("'workflow list' is not implemented yet.");
                        exit(1);
                    }
                    other => {
                        eprintln!("Unknown workflow subcommand: {other}");
                        exit(1);
                    }
                }
            }
            other => {
                eprintln!("Unknown command: {other}");
                print_help();
                exit(1);
            }
        }

        return Ok(());
    }

    print_help();

    Ok(())
}

fn print_help() {
    println!(
        r#"runner 0.1.0
Modern runner workflows application.

USAGE:
    runner [OPTIONS] <SUBCOMMAND>

OPTIONS:
    -c, --config <FILE>    Set pfad of config file
    -v, --verbose          Show extended output
    -h, --help             Help for this view
    -V, --version          Show version

SUBCOMMANDS:
    start                  Start the runner
    stop                   Stop the runner
    status                 Show current status
    help                   Help for this view"#
    );
}
