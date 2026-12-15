use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct MainConfig {
    simultaneous_container: u8,
    specific: String,
}

impl MainConfig {
    pub fn new(simultaneous_container: u8) -> Self {
        Self {
            simultaneous_container,
            specific: "default".to_string(),
        }
    }

    pub fn set_specific(&mut self, specific: String) {
        self.specific = specific;
    }

    pub fn simultaneous_container(&mut self) -> u8 {
        self.simultaneous_container
    }

    pub fn specific(&mut self) -> String {
        self.specific.clone()
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Workflow {
    version: u8,
    steps: Vec<Step>,
}

impl Workflow {
    pub fn new(version: u8, steps: Vec<Step>) -> Self {
        Self { version, steps }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Step {
    name: String,
    command: String,
}

impl Step {
    pub fn new(name: String, command: String) -> Self {
        Self { name, command }
    }
}
