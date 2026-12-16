use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use docker_api::{Container, Docker, Error, Exec, Images};
use docker_api::conn::TtyChunk;
use docker_api::models::ImageBuildChunk;
use docker_api::opts::{ContainerCreateOpts, ContainerRemoveOpts, ContainerStopOpts, ExecCreateOpts, ExecStartOpts, PullOpts};
use futures_util::StreamExt;
use tar::{Builder, EntryType, Header};

use crate::interaction::progress::{PullProgress, Spinner};

const WORKSPACE_DIR: &str = "/app";
const EXCLUDED_ARCHIVE_DIRS: &[&str] = &[".git", "target"];
static CONTAINER_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy)]
pub struct CopyStats {
    pub files: usize,
    pub bytes: u64,
}

pub struct DockerClient {
    docker: Docker,
    specific: String,
}

impl DockerClient {
    pub fn connect(specific: String, url: String) -> Result<Self, Error> {
        let docker = Docker::new(url)?;
        Ok(Self {
            docker,
            specific,
        })
    }

    pub async fn create_container(&mut self, name: String, image: String, local_image: bool, environment_variables: HashMap<String, String>, volumes: HashMap<String, String>) -> Result<Container, Box<dyn std::error::Error>> {
        let image = image.as_str();

        if !local_image {
            self.pull_image(image.to_string()).await?;
        }

        let spinner = Spinner::start(format!("Creating container ({image})"));

        let exists = match self.image_exists(image.to_string()).await {
            Ok(exists) => exists,
            Err(err) => {
                spinner.finish_err("Failed checking Docker image").await;
                return Err(err.into());
            }
        };

        if !exists {
            spinner
                .finish_err(format!("Image '{image}' not found"))
                .await;
            return Err(format!("Cannot find image {:?} for container {:?}", image, name).into());
        }

        let env: Vec<String> = environment_variables
            .into_iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect();

        let binds: Vec<String> = volumes
            .into_iter()
            .map(|(host, container)| format!("{host}:{container}"))
            .collect();

        let container_name = build_container_name(&self.specific, &name);

        let opts = ContainerCreateOpts::builder()
            .name(container_name)
            .image(image)
            .working_dir(WORKSPACE_DIR)
            .entrypoint(["sh", "-c"])
            .command(["trap 'exit 0' TERM INT; while :; do sleep 3600 & wait; done"])
            .tty(true)
            .attach_stdin(true)
            .volumes(binds)
            .env(env)
            .build();

        match self.docker.containers().create(&opts).await {
            Ok(container) => {
                spinner.finish_ok("Container created").await;
                Ok(container)
            }
            Err(err) => {
                spinner.finish_err("Failed creating container").await;
                Err(err.into())
            }
        }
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

        let container = self.docker.containers().get(id);
        let info = container.inspect().await?;
        let is_running = info
            .state
            .and_then(|state| state.running)
            .unwrap_or(false);

        if is_running {
            container.kill(None).await?;
        }

        container.remove(&opts).await
    }

    pub async fn send_command(&mut self, id: String, command: String) -> Result<(), Box<dyn std::error::Error>> {
        let create_ops = ExecCreateOpts::builder()
            .command(["sh", "-c", command.as_str()])
            .attach_stdout(true)
            .attach_stderr(true)
            .build();

        let exec = Exec::create(self.docker.clone(), id, &create_ops).await?;
        let mut multiplexer = exec.start(&ExecStartOpts::default()).await?;

        let mut had_output = false;
        let mut ended_with_newline = true;

        while let Some(chunk) = multiplexer.next().await {
            match chunk? {
                TtyChunk::StdOut(bytes) => {
                    if !bytes.is_empty() {
                        had_output = true;
                        ended_with_newline = bytes.ends_with(b"\n");
                        let mut out = io::stdout().lock();
                        let _ = out.write_all(&bytes);
                        let _ = out.flush();
                    }
                }
                TtyChunk::StdErr(bytes) => {
                    if !bytes.is_empty() {
                        had_output = true;
                        ended_with_newline = bytes.ends_with(b"\n");
                        let mut err = io::stderr().lock();
                        let _ = err.write_all(&bytes);
                        let _ = err.flush();
                    }
                }
                _ => {}
            }
        }

        if had_output && !ended_with_newline {
            println!();
        }

        let info = exec.inspect().await?;

        match info.exit_code {
            Some(0) => Ok(()),
            Some(code) => Err(format!("Command '{command}' failed with exit code {code}").into()),
            None => Err(format!("Command '{command}' finished without an exit code").into()),
        }
    }

    pub async fn copy_current_into_container(&mut self, id: String) -> Result<CopyStats, Box<dyn std::error::Error>> {
        self.copy_into_container(id, Path::new("."), Path::new(WORKSPACE_DIR))
            .await
    }

    pub async fn copy_into_container(&mut self, id: String, source: &Path, destination: &Path) -> Result<CopyStats, Box<dyn std::error::Error>> {
        let container = self.docker.containers().get(id);
        let tar_prefix = destination.strip_prefix("/").unwrap_or(destination);

        let mut archive = Builder::new(Vec::new());
        archive.follow_symlinks(false);
        let files = append_filtered_dir(&mut archive, source, tar_prefix)?;
        archive.finish()?;
        let tar_bytes = archive.into_inner()?;
        let bytes = tar_bytes.len() as u64;

        container
            .copy_to(Path::new("/"), tar_bytes.into())
            .await?;

        Ok(CopyStats { files, bytes })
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
        let mut progress = PullProgress::new(&image);

        while let Some(chunk) = stream.next().await {
            match chunk {
                Ok(ImageBuildChunk::Error { error, error_detail }) => {
                    let message = if error.is_empty() {
                        error_detail.message
                    } else {
                        error
                    };
                    progress.finish_err(&format!("Failed pulling image {image}"));
                    return Err(format!("Failed to pull image '{image}': {message}").into());
                }
                Ok(ImageBuildChunk::PullStatus {
                    status,
                    id,
                    progress_detail,
                    ..
                }) => {
                    progress.update(id, status, progress_detail);
                }
                Ok(ImageBuildChunk::Update { stream }) => {
                    let trimmed = stream.trim();
                    if !trimmed.is_empty() {
                        progress.update(None, trimmed.to_string(), None);
                    }
                }
                Ok(ImageBuildChunk::Digest { .. }) => {}
                Err(err) => {
                    progress.finish_err(&format!("Failed pulling image {image}"));
                    return Err(err.into());
                }
            }
        }

        progress.finish_ok();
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

fn build_container_name(specific: &str, name: &str) -> String {
    let specific = sanitize_container_name_part(specific, "default");
    let workflow = sanitize_container_name_part(name, "workflow");
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seq = CONTAINER_COUNTER.fetch_add(1, Ordering::Relaxed);

    format!("runner_{specific}_{workflow}_{timestamp}_{seq}")
}

fn sanitize_container_name_part(value: &str, fallback: &str) -> String {
    let mut sanitized = String::with_capacity(value.len());
    let mut last_was_underscore = false;

    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || ch == '.' || ch == '-' {
            sanitized.push(ch);
            last_was_underscore = false;
        } else if !last_was_underscore {
            sanitized.push('_');
            last_was_underscore = true;
        }
    }

    let trimmed = sanitized.trim_matches('_');
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

fn append_filtered_dir<W: io::Write>(
    archive: &mut Builder<W>,
    source: &Path,
    archive_prefix: &Path,
) -> io::Result<usize> {
    let mut current_prefix = PathBuf::new();
    for component in archive_prefix.components() {
        if let Component::Normal(part) = component {
            current_prefix.push(part);
            let mut header = Header::new_gnu();
            header.set_entry_type(EntryType::Directory);
            header.set_mode(0o755);
            header.set_size(0);
            header.set_cksum();
            archive.append_data(&mut header, &current_prefix, io::empty())?;
        }
    }

    append_dir_contents(archive, source, &current_prefix)
}

fn append_dir_contents<W: io::Write>(
    archive: &mut Builder<W>,
    source: &Path,
    archive_dir: &Path,
) -> io::Result<usize> {
    let mut file_count = 0usize;

    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let file_name = entry.file_name();

        if let Some(name) = file_name.to_str() {
            if EXCLUDED_ARCHIVE_DIRS.contains(&name) {
                continue;
            }
        }

        let entry_path = entry.path();
        let archive_path = if archive_dir.as_os_str().is_empty() {
            PathBuf::from(&file_name)
        } else {
            archive_dir.join(&file_name)
        };

        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            archive.append_dir(&archive_path, &entry_path)?;
            file_count += append_dir_contents(archive, &entry_path, &archive_path)?;
        } else if file_type.is_file() || file_type.is_symlink() {
            archive.append_path_with_name(&entry_path, &archive_path)?;
            file_count += 1;
        }
    }

    Ok(file_count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tar::Archive;

    #[test]
    fn container_name_is_sanitized_and_unique() {
        let first = build_container_name("my runner", "Build & Test!");
        let second = build_container_name("my runner", "Build & Test!");

        assert_ne!(first, second);
        assert!(first.starts_with("runner_my_runner_Build_Test_"));
        assert!(first
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')));

        let fallback = build_container_name("   ", "!!!");
        assert!(fallback.starts_with("runner_default_workflow_"));
    }

    #[test]
    fn filtered_archive_creates_destination_and_skips_target_and_git() {
        let temp_dir = std::env::temp_dir().join(format!(
            "runner_archive_test_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(temp_dir.join("src")).unwrap();
        fs::create_dir_all(temp_dir.join("target/debug")).unwrap();
        fs::create_dir_all(temp_dir.join(".git/objects")).unwrap();
        fs::write(temp_dir.join("Cargo.toml"), "[package]").unwrap();
        fs::write(temp_dir.join("src/main.rs"), "fn main() {}").unwrap();
        fs::write(temp_dir.join("target/debug/bin"), "huge").unwrap();
        fs::write(temp_dir.join(".git/HEAD"), "ref: refs/heads/main").unwrap();

        let mut builder = Builder::new(Vec::new());
        builder.follow_symlinks(false);
        append_filtered_dir(&mut builder, &temp_dir, Path::new("app")).unwrap();
        builder.finish().unwrap();
        let bytes = builder.into_inner().unwrap();

        let mut archive = Archive::new(bytes.as_slice());
        let paths: Vec<String> = archive
            .entries()
            .unwrap()
            .map(|e| e.unwrap().path().unwrap().to_string_lossy().into_owned())
            .collect();

        fs::remove_dir_all(&temp_dir).unwrap();

        assert!(paths.iter().any(|p| p == "app" || p == "app/"));
        assert!(paths.iter().any(|p| p == "app/Cargo.toml"));
        assert!(paths.iter().any(|p| p == "app/src/main.rs"));
        assert!(!paths.iter().any(|p| p.contains("target")));
        assert!(!paths.iter().any(|p| p.contains(".git")));
    }
}
