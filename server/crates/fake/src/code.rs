use std::{
    path::{Path, PathBuf},
    process::{Command as Quick, Stdio},
};

use axum::{
    body::Bytes,
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use tokio::{io::AsyncWriteExt, process::Command};

const RECEIVE: &str = "git-receive-pack";

pub(crate) fn heard(headers: &HeaderMap) -> String {
    let part =
        |name: &str| headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or("无").to_owned();
    format!("协议 {}，压缩 {}", part("git-protocol"), part("content-encoding"))
}

pub(crate) async fn branches(folder: Option<PathBuf>, service: &str, headers: &HeaderMap) -> Response {
    let kind = format!("application/x-{service}-advertisement");
    let Some(folder) = folder else {
        return ([("content-type", kind)], format!("{service} 的分支，{}", heard(headers))).into_response();
    };
    let told = git(&folder, service, "--http-backend-info-refs", headers, &[]).await;
    let head = format!("# service={service}\n");
    let mut body = format!("{:04x}{head}0000", head.len() + 4).into_bytes();
    body.extend(told);
    ([("content-type", kind)], body).into_response()
}

pub(crate) async fn objects(
    folder: Option<PathBuf>,
    service: &str,
    headers: &HeaderMap,
    asked: Bytes,
) -> Response {
    let kind = format!("application/x-{service}-result");
    let Some(folder) = folder else {
        let asked = String::from_utf8_lossy(&asked);
        return ([("content-type", kind)], format!("要的是 {asked}，{}", heard(headers))).into_response();
    };
    ([("content-type", kind)], git(&folder, service, "--stateless-rpc", headers, &asked).await)
        .into_response()
}

async fn git(folder: &Path, service: &str, mode: &str, headers: &HeaderMap, asked: &[u8]) -> Vec<u8> {
    let short = if service == RECEIVE { "receive-pack" } else { "upload-pack" };
    let mut command = Command::new("git");
    command.args([short, "--stateless-rpc"]).args((mode != "--stateless-rpc").then_some(mode)).arg(folder);
    if let Some(protocol) = headers.get("git-protocol") {
        command.env("GIT_PROTOCOL", protocol.to_str().unwrap());
    }
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(asked).await.unwrap();
    drop(input);
    child.wait_with_output().await.unwrap().stdout
}

pub(crate) fn open_branch(folder: &Path, name: &str, from: &str) {
    let done = Quick::new("git").current_dir(folder).args(["branch", name, from]).status().unwrap();
    assert!(done.success(), "建不了分支 {name}");
}

pub(crate) fn tip(folder: &Path, branch: &str) -> String {
    let asked = ["rev-parse", &format!("refs/heads/{branch}")];
    let done = Quick::new("git").current_dir(folder).args(asked).output().unwrap();
    String::from_utf8(done.stdout).unwrap().trim().to_owned()
}
