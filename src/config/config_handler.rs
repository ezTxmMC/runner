use std::{
    fs::{self},
    path::Path,
};

use serde::{Serialize, de::DeserializeOwned};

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

pub struct ConfigHandler<T> {
    pub config: Config<T>,
}

impl<T: Serialize + DeserializeOwned + Clone> ConfigHandler<T> {
    pub fn new(config: &Config<T>) -> Self {
        Self { config: config.clone() }
    }

    pub fn load(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let path = Path::new(&self.config.path).join(&self.config.filename);

        self.config.data = serde_json::from_str(&fs::read_to_string(&path)?)?;

        Ok(())
    }

    pub fn save(&self) -> Result<(), Box<dyn std::error::Error>> {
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
