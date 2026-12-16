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
    name: String,
    docker: DockerType,
    version: u8,
    steps: Vec<Step>,
}

impl Workflow {
    pub fn new(name: String, docker: DockerType, version: u8, steps: Vec<Step>) -> Self {
        Self { name, docker, version, steps }
    }

    pub fn name(&mut self) -> String {
        self.name.clone()
    }

    pub fn docker(&mut self) -> DockerType {
        self.docker.clone()
    }

    pub fn version(&mut self) -> u8 {
        self.version
    }

    pub fn steps(&mut self) -> Vec<Step> {
        self.steps.clone()
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DockerType {
    image: String,
    local: bool,
}

impl DockerType {
    pub fn new(image: String, local: bool) -> Self {
        Self { image, local }
    }

    pub fn image(&mut self) -> String {
        self.image.clone()
    }

    pub fn local(&mut self) -> bool {
        self.local
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Step {
    name: String,
    command: String,
    environment_variables: Vec<EnvironmentVariable>,
}

impl Step {
    pub fn new(name: String, command: String, environment_variables: Vec<EnvironmentVariable>) -> Self {
        Self { name, command, environment_variables }
    }

    pub fn name(&mut self) -> String {
        self.name.clone()
    }

    pub fn command(&mut self) -> String {
        self.command.clone()
    }

    pub fn environment_variables(&mut self) -> Vec<EnvironmentVariable> {
        self.environment_variables.clone()
    }
}


#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct EnvironmentVariable {
    name: String,
    value: String
}

impl EnvironmentVariable {
    pub fn new(name: String, value: String) -> Self {
        Self { name, value }
    }

    pub fn name(&mut self) -> String {
        self.name.clone()
    }

    pub fn value(&mut self) -> String {
        self.value.clone()
    }
}
