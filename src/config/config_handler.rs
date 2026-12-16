use crate::config::types::{DockerType, MainConfig, Workflow};
use serde::{Serialize, de::DeserializeOwned};
use std::collections::HashMap;
use std::error::Error;
use std::fs::read_dir;
use std::process::exit;
use std::{
    fs::{self},
    path::Path,
};

#[derive(Debug, Clone)]
pub struct Config<T> {
    path: String,
    filename: String,
    data: T,
}

impl<T> Config<T> {
    pub fn new(path: String, filename: String, data: T) -> Self {
        Self {
            path,
            filename,
            data,
        }
    }

    pub fn data(&mut self) -> T where T:Clone {
        self.data.clone()
    }
}

#[derive(Debug, Clone)]
pub struct ConfigHandler<T> {
    config: Config<T>,
}

impl<T: Serialize + DeserializeOwned + Clone> ConfigHandler<T> {
    pub fn new(config: &Config<T>) -> Self {
        Self { config: config.clone() }
    }

    pub fn load(&mut self) -> Result<(), Box<dyn Error>> {
        let path = Path::new(&self.config.path).join(&self.config.filename);

        self.config.data = serde_json::from_str(&fs::read_to_string(&path)?)?;

        Ok(())
    }

    pub fn save(&self) -> Result<(), Box<dyn Error>> {
        let dir = Path::new(&self.config.path);
        fs::create_dir_all(dir)?;

        let path = dir.join(&self.config.filename);
        let json = serde_json::to_string_pretty(&self.config.data)?;

        fs::write(path, json)?;

        Ok(())
    }

    pub fn data(&self) -> T {
        self.config.data.clone()
    }
}

pub fn initialize_workflow_configs() -> Result<HashMap<String, ConfigHandler<Workflow>>, Box<dyn Error>> {
    let path = Path::new(".runner-workflows");
    if !path.exists() || !path.is_dir() {
        println!("Found no workflows directory. Skipping runner.");
        exit(0);
    }

    let mut configs: HashMap<String, ConfigHandler<Workflow>> = HashMap::new();

    for entry in read_dir(path)? {
        let entry = entry?;

        if !entry.metadata()?.is_file() {
            continue;
        }

        let entry_path = entry.path();
        let file_name = entry
            .file_name()
            .into_string()
            .map_err(|_| format!("Workflow filename is not valid UTF-8: {}", entry_path.display()))?;
        let config = Config::new(
            path.to_str()
                .ok_or("Workflow directory path is not valid UTF-8")?
                .to_string(),
            file_name.clone(),
            Workflow::new(file_name.clone(), DockerType::new("debian:trixie".to_string(), false), 1, vec![]),
        );

        let mut config_handler = ConfigHandler::new(&config);
        config_handler.load().map_err(|error| {
            format!("Failed to load workflow file {}: {}", entry_path.display(), error)
        })?;

        configs.entry(file_name).or_insert(config_handler);
    }

    Ok(configs)
}

pub(crate) fn initialize_main_config() -> Result<ConfigHandler<MainConfig>, Box<dyn Error>> {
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
            .map_err(|err| format!("Failed saving runner config: {err}"))?;
    }
    main_config_handler
        .load()
        .map_err(|err| format!("Failed loading runner config: {err}"))?;

    Ok(main_config_handler)
}