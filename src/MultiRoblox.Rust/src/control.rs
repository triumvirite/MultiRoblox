use crate::{
    launch::{decode, Join},
    Result,
};
use serde_json::Value;
use std::{
    io::Read,
    sync::{mpsc, Arc},
    thread,
    time::Duration,
};
use tiny_http::{Header, Method, Request, Response, Server};

pub enum Command {
    Accounts,
    Instances,
    Terminate(String),
    Launch(String, Join),
}
pub type Call = (Command, mpsc::Sender<Result<Value>>);

pub struct Host(Arc<Server>);

impl Drop for Host {
    fn drop(&mut self) {
        self.0.unblock();
    }
}

impl Host {
    pub fn listen(
        port: u16,
        key: String,
        dispatch: impl Fn(Call) + Send + 'static,
    ) -> Result<Self> {
        if key.trim().is_empty() {
            return Err("Set an API key first.".into());
        }
        let server = Arc::new(Server::http(("127.0.0.1", port)).map_err(|e| e.to_string())?);
        let listener = server.clone();
        thread::spawn(move || {
            while let Ok(mut req) = listener.recv() {
                let (status, body) = if !req
                    .headers()
                    .iter()
                    .any(|h| h.field.equiv("Key") && h.value.as_str() == key)
                {
                    (403, "Key header required".into())
                } else {
                    match parse(&mut req) {
                        Ok(command) => {
                            let (tx, rx) = mpsc::channel();
                            dispatch((command, tx));
                            match rx.recv_timeout(Duration::from_secs(8)) {
                                Ok(Ok(value)) => (200, value.to_string()),
                                Ok(Err(error)) => (400, error),
                                Err(_) => (503, "App unavailable".into()),
                            }
                        }
                        Err(e) => (400, e),
                    }
                };
                let mime = if status == 200 {
                    "application/json"
                } else {
                    "text/plain"
                };
                let response = Response::from_string(body)
                    .with_status_code(status)
                    .with_header(Header::from_bytes("Content-Type", mime).unwrap());
                let _ = req.respond(response);
            }
        });
        Ok(Self(server))
    }
}

fn parse(req: &mut Request) -> Result<Command> {
    let url = req.url().to_owned();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    let param = |key: &str| {
        decode(
            query
                .split('&')
                .filter_map(|p| p.split_once('='))
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v)
                .unwrap_or(""),
        )
    };
    match (req.method(), path) {
        (Method::Get, "/GetAccounts") => Ok(Command::Accounts),
        (Method::Get, "/GetInstances") => Ok(Command::Instances),
        (Method::Post, "/TerminateAccount") => Ok(Command::Terminate(param("account")?)),
        (Method::Get, "/GetLaunchAccount") => Ok(Command::Launch(
            param("account")?,
            Join::parse(&param("placeId")?, &param("jobId")?)?,
        )),
        (Method::Post, "/LaunchAccount") => {
            if req.body_length().unwrap_or(usize::MAX) > 8192 {
                return Err("Invalid request length".into());
            }
            let v: Value =
                serde_json::from_reader(req.as_reader().take(8192)).map_err(|_| "Invalid JSON")?;
            let arg = |name: &str| v[name].as_str().unwrap_or("");
            let place = if v["placeId"].is_number() {
                v["placeId"].to_string()
            } else {
                arg("placeId").into()
            };
            Ok(Command::Launch(
                arg("account").into(),
                Join::parse(&place, arg("jobId"))?,
            ))
        }
        _ => Err("Unknown route".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, net::TcpStream};
    #[test]
    fn loopback_requires_header() {
        let host = Host::listen(0, "test-only".into(), |(cmd, tx)| {
            assert!(matches!(cmd, Command::Instances));
            tx.send(Ok(serde_json::json!([]))).unwrap();
        })
        .unwrap();
        let addr = host.0.server_addr().to_ip().unwrap();
        assert!(addr.ip().is_loopback());
        for (key, status) in [("wrong", "403"), ("test-only", "200")] {
            let mut stream = TcpStream::connect(addr).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            write!(stream,"GET /GetInstances HTTP/1.1\r\nHost: localhost\r\nKey: {key}\r\nConnection: close\r\n\r\n").unwrap();
            let mut buf = [0u8; 128];
            let n = stream.read(&mut buf).unwrap();
            assert!(String::from_utf8_lossy(&buf[..n]).starts_with(&format!("HTTP/1.1 {status}")));
        }
    }
}
