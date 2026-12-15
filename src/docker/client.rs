use std::collections::HashMap;
use docker_api::{Container, Docker, Error, Images};
use docker_api::opts::{ContainerCreateOpts, ContainerRemoveOpts, ContainerStopOpts, PullOpts};
use futures_util::StreamExt;

pub struct DockerClient {
    docker: Docker,
    specific: String,
}

impl DockerClient {
    pub fn connect(specific: String, url: String) -> Self {
        let docker = Docker::new(url).unwrap();
        Self {
            docker,
            specific,
        }
    }

    pub async fn create_container(&mut self, name: String, image: String, local_image: bool, environment_variables: HashMap<String, String>, volumes: HashMap<String, String>) -> Result<Container, Error> {
        let image = image.as_str();

        if !local_image {
            self.pull_image(image.to_string()).await.expect("TODO: panic message");
        }

        if !self.image_exists(image.to_string()).await? {
            panic!("Cannot find image {:?} for container: {:?}", image.to_string(), name)
        }

        let env: Vec<String> = environment_variables
            .into_iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect();

        let binds: Vec<String> = volumes
            .into_iter()
            .map(|(host, container)| format!("{host}:{container}"))
            .collect();

        let opts = ContainerCreateOpts::builder()
            .name(format!("runner_{}_{}", self.specific, name))
            .image(image)
            .tty(true)
            .attach_stdin(true)
            .volumes(binds)
            .env(env)
            .build();

        self.docker.containers().create(&opts).await
    }

    pub async fn start_container(&mut self, id: String) -> Result<(), Error> {
        match self.docker.containers().get(id).start().await {
            Ok(()) => Ok(()),
            Err(Error::Fault { code, .. }) if code.as_u16() == 304 => Ok(()),
            Err(e) => Err(e),
        }
    }

    pub async fn stop_container(&mut self, id: String) -> Result<(), Error> {
        let opts = ContainerStopOpts::builder()
            .build();

        self.docker.containers().get(id).stop(&opts).await
    }

    pub async fn remove_container(&mut self, id: String) -> Result<String, Error> {
        let opts = ContainerRemoveOpts::builder()
            .build();

        self.docker.containers().get(id).remove(&opts).await
    }

    pub async fn pull_image(&mut self, image: String) -> Result<(), Box<dyn std::error::Error>> {
        let (repo, tag) = split_image_ref(&image);
        let mut opts_builder = PullOpts::builder().image(repo);
        if let Some(tag) = tag {
            opts_builder = opts_builder.tag(tag);
        }
        let opts = opts_builder.build();

        let images = self.list_images();
        let mut stream = images.pull(&opts);
        while let Some(chunk) = stream.next().await {
            println!("{:?}", chunk)
        }

        Ok(())
    }

    async fn image_exists(&mut self, image_name: String) -> Result<bool, Error> {
        match self.docker.images().get(image_name).inspect().await {
            Ok(_) => Ok(true),
            Err(Error::Fault { code, .. }) if code.as_u16() == 404 => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn list_images(&mut self) -> Images {
        self.docker.images()
    }
}

fn split_image_ref(image: &str) -> (&str, Option<&str>) {
    if let Some((name_part, digest)) = image.split_once('@') {
        let repo = strip_tag(name_part).0;
        return (repo, Some(digest));
    }

    strip_tag(image)
}

fn strip_tag(image: &str) -> (&str, Option<&str>) {
    let last_slash = image.rfind('/');
    if let Some(colon) = image.rfind(':') {
        if last_slash.map_or(true, |slash| colon > slash) {
            return (&image[..colon], Some(&image[colon + 1..]));
        }
    }

    (image, None)
}
