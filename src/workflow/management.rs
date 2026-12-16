use std::collections::HashMap;
use std::error::Error;
use std::time::{Duration, Instant};
use tokio::time::sleep;
use crate::config::config_handler;
use crate::config::config_handler::ConfigHandler;
use crate::config::types::{MainConfig, Workflow};
use crate::docker::client::DockerClient;
use crate::interaction::progress::{self, Spinner};

pub struct WorkflowManagement {
    docker_client: DockerClient,
    main_config: MainConfig,
    configs: HashMap<String, ConfigHandler<Workflow>>,
    current_running: u8,
}

impl WorkflowManagement {
    pub fn new(specific: String, socket: String, main_config: MainConfig) -> Result<Self, Box<dyn Error>> {
        let docker_client = DockerClient::connect(specific, socket)?;
        let configs = config_handler::initialize_workflow_configs()?;

        Ok(Self { docker_client, main_config, configs, current_running: 0 })
    }

    pub async fn run_workflow(&mut self, mut workflow: Workflow) -> Result<(), Box<dyn Error>> {
        let name = workflow.name();
        let image = workflow.docker().image();
        let local_image = workflow.docker().local();

        if self.main_config.simultaneous_container() <= self.current_running {
            let spinner = Spinner::start("Waiting for available container slot");
            while self.main_config.simultaneous_container() <= self.current_running {
                sleep(Duration::from_secs(30)).await;
            }
            spinner.finish_ok("Container slot acquired").await;
        }

        let container = self.docker_client
            .create_container(name, image, local_image, HashMap::new(), HashMap::new())
            .await?;
        let container_id = container.id().to_string();
        self.current_running += 1;

        let run_result: Result<(), Box<dyn Error>> = async {
            let start_spinner = Spinner::start("Starting container");
            match self.docker_client.start_container(container_id.clone()).await {
                Ok(()) => start_spinner.finish_ok("Container started").await,
                Err(err) => {
                    start_spinner.finish_err("Failed starting container").await;
                    return Err(err.into());
                }
            }

            let copy_spinner = Spinner::start("Copying workspace to /app");
            match self.docker_client.copy_current_into_container(container_id.clone()).await {
                Ok(stats) => {
                    let file_label = if stats.files == 1 { "file" } else { "files" };
                    copy_spinner
                        .finish_ok(format!(
                            "Copied workspace to /app ({} {file_label}, {})",
                            stats.files,
                            progress::format_bytes(stats.bytes)
                        ))
                        .await;
                }
                Err(err) => {
                    copy_spinner.finish_err("Failed copying workspace to /app").await;
                    return Err(err);
                }
            }

            let steps = workflow.steps();
            let total_steps = steps.len();
            for (idx, mut step) in steps.into_iter().enumerate() {
                let step_name = step.name();
                let step_cmd = step.command();
                let step_start = Instant::now();

                progress::print_step_header(idx + 1, total_steps, &step_name, &step_cmd);
                match self.docker_client.send_command(container_id.clone(), step_cmd).await {
                    Ok(()) => progress::print_step_ok(&step_name, step_start.elapsed()),
                    Err(err) => {
                        progress::print_step_err(&step_name, step_start.elapsed());
                        return Err(err);
                    }
                }
            }

            Ok(())
        }
        .await;

        let cleanup_spinner = Spinner::start("Cleaning up container");
        let stop_result = self.docker_client.stop_container(container_id.clone()).await;
        let remove_result = self.docker_client.remove_container(container_id).await;
        self.current_running = self.current_running.saturating_sub(1);

        let stop_failed = matches!(
            &stop_result,
            Err(err) if !matches!(err, docker_api::Error::Fault { code, .. } if code.as_u16() == 304)
        );

        match (&remove_result, stop_failed) {
            (Ok(_), false) => cleanup_spinner.finish_ok("Container cleaned up").await,
            (Ok(_), true) => {
                cleanup_spinner
                    .finish_ok("Container removed (stop reported warning)")
                    .await;
                if let Err(err) = &stop_result {
                    eprintln!("  Warning: Failed stopping container: {err}");
                }
            }
            (Err(err), _) => {
                cleanup_spinner.finish_err("Failed removing container").await;
                if run_result.is_ok() {
                    return Err(format!("Failed removing container: {err}").into());
                }
                eprintln!("  Warning: Failed removing container during cleanup: {err}");
            }
        }

        run_result
    }

    pub fn configs(&mut self) -> HashMap<String, ConfigHandler<Workflow>> {
        self.configs.clone()
    }
}
