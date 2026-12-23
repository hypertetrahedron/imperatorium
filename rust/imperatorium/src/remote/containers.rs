//! Containers to set up (Settings > Remotes and Containers): `docker ps` on
//! this computer and on each SSH remote, and `docker inspect` of one for a
//! Test. Nothing here changes a container; setting one up is `remote add`
//! on a container route (remote_cli).
//!
//! A host and a container on it are two places, each with its own home and
//! its own `claude agents`: the sessions VS Code runs in a dev container are
//! listed only inside it, so the host's route never shows them.

use super::*;

/// One JSON array per container, so a label holding commas or JSON (a dev
/// container's metadata) cannot split a field.
const PS_FORMAT: &str = r#"[{{json .Names}},{{json .ID}},{{json .Image}},{{json .Status}},{{json .Networks}},{{json (.Label "devcontainer.local_folder")}},{{json (.Label "devcontainer.metadata")}}]"#;
const INSPECT_FORMAT: &str = r#"[{{json .State.Status}},{{json .HostConfig.NetworkMode}},{{json .Config.User}},{{json (index .Config.Labels "devcontainer.metadata")}}]"#;
const DOCKER_TIMEOUT: f64 = 20.0;

/// The docker program on this computer: IMPERATORIUM_DOCKER replaces it
/// for tests, as IMPERATORIUM_SSH does ssh.
pub fn local_docker() -> String {
    crate::paths::env_nonempty("IMPERATORIUM_DOCKER").unwrap_or_else(|| "docker".into())
}

/// A running container as `docker ps` lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub name: String,
    pub id: String,
    pub image: String,
    pub status: String,
    pub networks: String,
    /// `devcontainer.local_folder`: the folder VS Code opened it for.
    pub folder: String,
    /// The dev container's `remoteUser`: who its terminals and sessions run as.
    pub remote_user: Option<String>,
}

impl Found {
    pub fn to_json(&self) -> Value {
        json!({"name": self.name, "id": self.id, "image": self.image, "status": self.status,
               "networks": self.networks, "folder": self.folder, "remote_user": self.remote_user,
               "devcontainer": !self.folder.is_empty() || self.remote_user.is_some()})
    }
}

/// What `docker inspect` says of one container, for a Test.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inspected {
    pub state: String,
    pub network: String,
    /// The image's default user (`docker exec` without -u), "" for root.
    pub user: String,
    pub remote_user: Option<String>,
}

/// The dev container's `remoteUser` from its `devcontainer.metadata` label
/// (a JSON array of the merged configs; the last one that names it wins).
pub fn remote_user_of(metadata: &str) -> Option<String> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(metadata) else {
        return None;
    };
    items
        .iter()
        .filter_map(|i| i.get("remoteUser").and_then(Value::as_str))
        .rfind(|u| !u.is_empty())
        .map(str::to_string)
}

/// `docker ps --format PS_FORMAT`'s lines as containers. A line that is not
/// one is skipped.
pub fn parse_ps(text: &str) -> Vec<Found> {
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    text.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .filter_map(|v| match v {
            Value::Array(f) if f.len() >= 7 && !s(&f[0]).is_empty() => Some(Found {
                name: s(&f[0]),
                id: s(&f[1]),
                image: s(&f[2]),
                status: s(&f[3]),
                networks: s(&f[4]),
                folder: s(&f[5]),
                remote_user: remote_user_of(&s(&f[6])),
            }),
            _ => None,
        })
        .collect()
}

pub fn parse_inspect(text: &str) -> Result<Inspected, String> {
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    match serde_json::from_str::<Value>(text.trim()) {
        Ok(Value::Array(f)) if f.len() >= 4 => Ok(Inspected {
            state: s(&f[0]),
            network: s(&f[1]),
            user: s(&f[2]),
            remote_user: remote_user_of(&s(&f[3])),
        }),
        _ => Err(format!("docker inspect did not answer as expected: {}", take(strip(text), 120))),
    }
}

/// `docker ARGS` where the containers are: on this computer (`ssh` None) or
/// on the SSH host. Its stdout, or what went wrong in a line.
pub fn docker_side(ssh: Option<&str>, docker: &str, args: &[String]) -> Result<String, String> {
    let done = match ssh {
        None => run_argv(docker, args, None, DOCKER_TIMEOUT).map_err(|e| {
            if e.contains("could not run") {
                format!("{docker} is not installed on this computer, or not on PATH")
            } else {
                e
            }
        })?,
        Some(dest) => {
            crate::remote_cli::check_host_name(dest)?;
            unsafe_route(Some(dest), Some("x"), docker, None)?;
            let words: Vec<String> = args.iter().map(|a| sh_quote(a)).collect();
            let mut a = ssh_base();
            a.extend([dest.to_string(), format!("{docker} {}", words.join(" "))]);
            run_argv(&ssh_program(), &a, None, DOCKER_TIMEOUT)?
        }
    };
    if done.code != 0 {
        let said = text(&done.stderr);
        let fallback = format!("{docker} exited {}", done.code);
        let line = last_line(&said, fallback);
        // ssh's own failure (the login, the connection) is 255.
        if done.code == 255 {
            if let Some(dest) = ssh {
                return Err(format!("cannot reach {dest}: {line}"));
            }
        }
        // A remote shell with no docker says so as exit 127.
        if done.code == 127 && ssh.is_some() {
            return Err(format!("{docker} is not installed on {} (or not on its PATH): {line}", ssh.unwrap_or("")));
        }
        return Err(line);
    }
    Ok(text(&done.stdout))
}

/// The running containers on this computer (`ssh` None) or an SSH host.
pub fn find(ssh: Option<&str>, docker: &str) -> Result<Vec<Found>, String> {
    let args: Vec<String> = ["ps", "--format", PS_FORMAT].map(String::from).to_vec();
    docker_side(ssh, docker, &args).map(|out| parse_ps(&out))
}

pub fn inspect(ssh: Option<&str>, docker: &str, name: &str) -> Result<Inspected, String> {
    if name.trim_start().starts_with('-') {
        return Err("a container name cannot start with '-'".into());
    }
    let args: Vec<String> = ["inspect", "--type", "container", "--format", INSPECT_FORMAT, name].map(String::from).to_vec();
    docker_side(ssh, docker, &args).and_then(|out| parse_inspect(&out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docker_ps_lines_are_read() {
        let meta = r#"[{"id":"ghcr.io/devcontainers/features/node:1"},{"remoteUser":"node"},{"remoteUser":"vscode","containerEnv":{"A":"b,c"}}]"#;
        let line = json!(["focused_hopper", "abc123", "mcr.microsoft.com/devcontainers/base", "Up 3 hours", "bridge",
                          "C:\\src\\proj", meta]).to_string();
        let got = parse_ps(&format!("{line}\nnot json\n[\"\",\"x\",\"\",\"\",\"\",\"\",\"\"]\n[\"plain\",\"d\",\"redis\",\"Up\",\"host\",\"\",\"\"]\n"));
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!(got[0].name, "focused_hopper");
        assert_eq!(got[0].folder, "C:\\src\\proj");
        assert_eq!(got[0].remote_user.as_deref(), Some("vscode"), "the last remoteUser wins");
        assert_eq!(got[0].to_json()["devcontainer"], json!(true));
        assert_eq!(got[1].remote_user, None);
        assert_eq!(got[1].to_json()["devcontainer"], json!(false));
    }

    #[test]
    fn remote_user_needs_a_metadata_array() {
        assert_eq!(remote_user_of(""), None);
        assert_eq!(remote_user_of("{\"remoteUser\":\"x\"}"), None);
        assert_eq!(remote_user_of("[{\"remoteUser\":\"\"}]"), None);
        assert_eq!(remote_user_of("[{\"remoteUser\":\"a\"},{}]").as_deref(), Some("a"));
    }

    #[test]
    fn docker_inspect_is_read() {
        let got = parse_inspect("[\"running\",\"host\",\"\",\"[{\\\"remoteUser\\\":\\\"vscode\\\"}]\"]\n").unwrap();
        assert_eq!((got.state.as_str(), got.network.as_str(), got.user.as_str()), ("running", "host", ""));
        assert_eq!(got.remote_user.as_deref(), Some("vscode"));
        assert!(parse_inspect("Error: no such object").is_err());
    }

    #[test]
    fn a_name_that_reads_as_an_option_is_refused() {
        assert!(inspect(None, "docker", "-v").is_err());
        assert!(docker_side(Some("-oProxyCommand=calc"), "docker", &[]).is_err());
        assert!(docker_side(Some("host"), "docker; calc", &[]).is_err());
    }
}
