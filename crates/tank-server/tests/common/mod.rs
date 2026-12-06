#![allow(dead_code)]

use std::path::Path;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tank_proto::{ClientMsg, Frame, PROTOCOL_VERSION, ServerMsg, Speed};
use tank_server::run::RunDir;
use tank_server::{ServeOptions, ServerHandle, serve};
use tank_sim::Config;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

pub fn small_config(seed: u64) -> Config {
    let mut c = Config {
        seed,
        ..Config::default()
    };
    c.world.width = 64;
    c.world.height = 64;
    c.engine.founders = 200;
    c.engine.population_floor = 40;
    // Fast and simple: most server tests don't need minds.
    c.engine.controller = "random".into();
    c.engine.plenty_years = 0.0;
    c
}

pub fn new_run(dir: &Path, cfg: &Config) -> RunDir {
    let rd = RunDir::new(dir.join("run"));
    rd.create(cfg).unwrap();
    rd
}

pub fn opts(rd: &RunDir, speed: Speed) -> ServeOptions {
    let mut o = ServeOptions::new(rd.clone());
    o.bind = "127.0.0.1:0".parse().unwrap();
    o.dist = rd.path.join("no-dist");
    o.speed = speed;
    o
}

pub async fn start(o: ServeOptions) -> ServerHandle {
    serve(o).await.expect("server starts")
}

/// Wait until the sim reaches `tick` (it must be configured to stop there or run past it).
pub async fn wait_tick(h: &ServerHandle, tick: u64) -> (u64, u64) {
    for _ in 0..6000 {
        if let Some((t, hash)) = h.hash().await
            && t >= tick
        {
            return (t, hash);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never reached tick {tick}");
}

pub struct Client {
    pub ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
}

impl Client {
    pub async fn raw(addr: std::net::SocketAddr) -> Client {
        let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
            .await
            .expect("connect");
        Client { ws }
    }

    /// Connect and complete the handshake; returns the client and the welcome.
    pub async fn connect(addr: std::net::SocketAddr) -> (Client, tank_proto::Welcome) {
        let mut c = Client::raw(addr).await;
        c.send(&ClientMsg::Hello {
            version: PROTOCOL_VERSION,
        })
        .await;
        match c.recv().await {
            ServerMsg::Welcome(w) => (c, *w),
            other => panic!("expected welcome, got {other:?}"),
        }
    }

    pub async fn send(&mut self, m: &ClientMsg) {
        self.ws
            .send(Message::Binary(tank_proto::encode(m).into()))
            .await
            .unwrap();
    }

    pub async fn try_recv(&mut self, wait: Duration) -> Option<ServerMsg> {
        loop {
            let m = tokio::time::timeout(wait, self.ws.next())
                .await
                .ok()??
                .ok()?;
            match m {
                Message::Binary(b) => return Some(tank_proto::decode(&b).expect("decodes")),
                Message::Close(_) => return None,
                _ => continue,
            }
        }
    }

    pub async fn recv(&mut self) -> ServerMsg {
        self.try_recv(Duration::from_secs(10))
            .await
            .expect("message within 10s")
    }

    /// Next frame, skipping other messages.
    pub async fn frame(&mut self) -> Frame {
        loop {
            if let ServerMsg::Frame(f) = self.recv().await {
                return *f;
            }
        }
    }
}
