use std::error::Error;

use demand::{Confirm, Input};

use crate::config::config_handler::{Config, ConfigHandler};
use crate::config::types::{Step, Workflow};

pub fn prompt_workflow() -> Result<Workflow, Box<dyn Error>> {
    let version_raw = Input::new("Workflow version")
        .description("Schema version of the workflow (leave empty for 1)")
        .placeholder("1")
        .prompt("Version: ")
        .validation(|s: &str| {
            let trimmed = s.trim();
            if trimmed.is_empty() || trimmed.parse::<u8>().is_ok() {
                Ok(())
            } else {
                Err("Please enter a valid number between 0 and 255")
            }
        })
        .run()?;

    let version: u8 = if version_raw.trim().is_empty() {
        1
    } else {
        version_raw.trim().parse()?
    };

    let mut steps: Vec<Step> = Vec::new();

    loop {
        let step_num = steps.len() + 1;

        let name_title = format!("Step #{step_num} - Name");
        let name = Input::new(name_title.as_str())
            .description("Display name of this workflow step")
            .placeholder("e.g. Build & Test")
            .prompt("Name: ")
            .validation(|s: &str| {
                if s.trim().is_empty() {
                    Err("Step name cannot be empty")
                } else {
                    Ok(())
                }
            })
            .run()?;

        let cmd_title = format!("Step #{step_num} - Command");
        let command = Input::new(cmd_title.as_str())
            .description("Command to execute in this step")
            .placeholder("e.g. cargo test")
            .prompt("Command: ")
            .validation(|s: &str| {
                if s.trim().is_empty() {
                    Err("Command cannot be empty")
                } else {
                    Ok(())
                }
            })
            .run()?;

        steps.push(Step::new(name.trim().to_string(), command.trim().to_string()));

        let add_more = Confirm::new("Add another step?")
            .affirmative("Yes")
            .negative("No")
            .run()?;

        if !add_more {
            break;
        }
    }

    Ok(Workflow::new(version, steps))
}

pub fn add_workflow() -> Result<(), Box<dyn Error>> {
    let filename_raw = Input::new("Workflow file name")
        .description("Will be saved in .runner-workflows/")
        .placeholder("e.g. ci.json")
        .prompt("File: ")
        .validation(|s: &str| {
            if s.trim().is_empty() {
                Err("File name cannot be empty")
            } else {
                Ok(())
            }
        })
        .run()?;

    let trimmed = filename_raw.trim();
    let filename = if trimmed.ends_with(".json") {
        trimmed.to_string()
    } else {
        format!("{trimmed}.json")
    };

    let workflow = prompt_workflow()?;
    let config = Config::new(".runner-workflows".to_string(), filename, workflow);
    ConfigHandler::new(&config).save()?;

    Ok(())
}
