pub mod config;
pub mod docker;
pub mod interaction;

use std::collections::HashMap;
use std::env;
use std::error::Error;
use std::fs::read_dir;
use std::path::Path;
use std::process::exit;
use std::thread::sleep;
use std::time::Duration;

use crate::config::config_handler::{Config, ConfigHandler};
use crate::config::types::{MainConfig, Workflow};
use crate::docker::client::DockerClient;
use crate::interaction::cli;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();

    if args.len() != 0 {
        match args[0].to_lowercase().as_str() {
            "workflow" => {
                if args.len() < 2 {
                    exit(0)
                }

                match args[1].to_lowercase().as_str() {
                    "add" => {
                        cli::add_workflow()?;
                    }
                    _ => exit(0),
                }
            }
            _ => exit(0),
        }

        exit(0)
    }

    let main_config_path = Path::new("runner.json");

    let main_config = Config::new(
        ".".to_string(),
        main_config_path.to_str().unwrap().to_string(),
        MainConfig::new(2),
    );

    let mut main_config_handler = ConfigHandler::new(&main_config);
    if !main_config_path.exists() || !main_config_path.is_file() {
        main_config_handler
            .save()
            .expect("Failed saving runner config.");
    }
    main_config_handler
        .load()
        .expect("Failed loading runner config.");

    let path = Path::new(".runner-workflows");
    if !path.exists() || !path.is_dir() {
        println!("Found no workflows directory. Skipping runner.");
        exit(0);
    }

    let mut configs: HashMap<String, ConfigHandler<Workflow>> = HashMap::new();

    for entry in read_dir(".runner-workflows")? {
        let entry = entry?;
        if !entry.metadata()?.is_file() {
            continue;
        }

        let file_name = entry.file_name().into_string().unwrap();
        let config = Config::new(
            path.to_str().unwrap().to_string(),
            file_name.clone(),
            Workflow::new(1, vec![]),
        );

        let mut config_handler = ConfigHandler::new(&config);
        config_handler.load().unwrap_or_else(|error| {
            panic!("Failed to load workflow file {}: {}", path.display(), error)
        });

        configs.entry(file_name).or_insert(config_handler);
    }

    let mut docker_client = DockerClient::connect(
        main_config_handler.data().specific(),
        "unix:///var/run/docker.sock".parse().unwrap(),
    );
    let container = docker_client
        .create_container(
            "TEST".parse().unwrap(),
            "debian:trixie".parse().unwrap(),
            false,
            HashMap::new(),
            HashMap::new(),
        )
        .await
        .expect("Failed creating container.");

    docker_client
        .start_container(container.id().to_string())
        .await
        .expect("Failed starting container.");

    sleep(Duration::from_secs(10));

    docker_client
        .stop_container(container.id().to_string())
        .await
        .expect("Failed stopping container.");

    sleep(Duration::from_secs(2));

    docker_client
        .remove_container(container.id().to_string())
        .await
        .expect("Failed removing container.");

    Ok(())
}
