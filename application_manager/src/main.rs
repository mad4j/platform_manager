use std::collections::HashMap;
use std::sync::Arc;

use clap::Parser;
use tokio::sync::Mutex;
use tonic::transport::Server;
use tonic::{Request, Response, Status};
use uuid::Uuid;

pub mod proto {
    pub mod application_manager {
        tonic::include_proto!("application_manager");
    }
    pub mod deploy_manager {
        tonic::include_proto!("deploy_manager");
    }
}

use proto::application_manager::application_manager_server::{
    ApplicationManager, ApplicationManagerServer,
};
use proto::application_manager::{
    ActivateApplicationRequest, ActivateApplicationResponse, ActiveApplication,
    ListActiveApplicationsRequest, ListActiveApplicationsResponse, TerminateApplicationRequest,
    TerminateApplicationResponse,
};
use proto::deploy_manager::{deploy_manager_client::DeployManagerClient, DeployRequest};

/// Metadata tracked in memory for a deployed application instance.
/// Only the human-readable name is retained; the unique ID is stored
/// as the corresponding HashMap key.
struct ActiveApp {
    app_name: String,
}

struct ApplicationManagerService {
    deploy_address: String,
    active_apps: Arc<Mutex<HashMap<String, ActiveApp>>>,
}

#[tonic::async_trait]
impl ApplicationManager for ApplicationManagerService {
    async fn activate_application(
        &self,
        request: Request<ActivateApplicationRequest>,
    ) -> Result<Response<ActivateApplicationResponse>, Status> {
        let req = request.into_inner();
        let app_name_hint = extract_app_name(&req.yaml_content);

        let mut deploy_client = DeployManagerClient::connect(self.deploy_address.clone())
            .await
            .map_err(|e| {
                Status::unavailable(format!("Failed to connect to DeployManager: {}", e))
            })?;

        let deploy_request = DeployRequest {
            yaml_content: req.yaml_content,
            env_vars: req.env_vars,
        };

        let deploy_response = deploy_client
            .deploy(deploy_request)
            .await
            .map_err(|e| Status::internal(format!("DeployManager error: {}", e)))?
            .into_inner();

        if !deploy_response.success {
            return Ok(Response::new(ActivateApplicationResponse {
                success: false,
                application_id: String::new(),
                report: deploy_response.report,
            }));
        }

        let application_id = Uuid::new_v4().to_string();
        let app_name =
            app_name_hint.unwrap_or_else(|| format!("app-{}", &application_id[..8]));

        self.active_apps
            .lock()
            .await
            .insert(application_id.clone(), ActiveApp { app_name });

        Ok(Response::new(ActivateApplicationResponse {
            success: true,
            application_id,
            report: deploy_response.report,
        }))
    }

    async fn list_active_applications(
        &self,
        _request: Request<ListActiveApplicationsRequest>,
    ) -> Result<Response<ListActiveApplicationsResponse>, Status> {
        let apps = self.active_apps.lock().await;
        let applications = apps
            .iter()
            .map(|(id, app)| ActiveApplication {
                application_id: id.clone(),
                app_name: app.app_name.clone(),
            })
            .collect();

        Ok(Response::new(ListActiveApplicationsResponse {
            applications,
        }))
    }

    async fn terminate_application(
        &self,
        request: Request<TerminateApplicationRequest>,
    ) -> Result<Response<TerminateApplicationResponse>, Status> {
        let req = request.into_inner();
        let mut apps = self.active_apps.lock().await;

        if apps.remove(&req.application_id).is_some() {
            Ok(Response::new(TerminateApplicationResponse {
                success: true,
                message: format!(
                    "Application {} terminated successfully",
                    req.application_id
                ),
            }))
        } else {
            Ok(Response::new(TerminateApplicationResponse {
                success: false,
                message: format!("Application {} not found", req.application_id),
            }))
        }
    }
}

/// Try to extract a `name:` value from the top level of a YAML string.
fn extract_app_name(yaml_content: &str) -> Option<String> {
    for line in yaml_content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("name:") {
            let name = rest
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

#[derive(Parser, Debug)]
#[command(
    name = "application_manager",
    about = "ApplicationManager gRPC server – orchestrates application lifecycle via DeployManager",
    version
)]
struct Cli {
    /// Address of the DeployManager gRPC service (e.g. http://[::1]:50051)
    #[arg(long, default_value = "http://[::1]:50051")]
    deploy_address: String,

    /// Address on which to listen for ApplicationManager requests (e.g. [::1]:50052)
    #[arg(long, default_value = "[::1]:50052")]
    listen_address: String,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    let addr = cli.listen_address.parse()?;

    let service = ApplicationManagerService {
        deploy_address: cli.deploy_address,
        active_apps: Arc::new(Mutex::new(HashMap::new())),
    };

    println!("ApplicationManager listening on {}", addr);

    Server::builder()
        .add_service(ApplicationManagerServer::new(service))
        .serve(addr)
        .await?;

    Ok(())
}
