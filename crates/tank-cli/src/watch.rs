//! `tank-cli tail` and `tank-cli dump`: watch a running tank from the terminal.

use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tank_proto::{
    Cause, ClientMsg, Frame, Lod, PROTOCOL_VERSION, ServerMsg, Viewport, WireEventKind,
};
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

fn ws_url(url: &str) -> String {
    let url = if url.contains("://") {
        url.to_owned()
    } else {
        format!("ws://{url}")
    };
    let after_scheme = &url[url.find("://").unwrap() + 3..];
    if after_scheme.contains('/') {
        url
    } else {
        format!("{url}/ws")
    }
}

async fn connect(url: &str, lod: Lod) -> Result<(Ws, tank_proto::Welcome), String> {
    let url = ws_url(url);
    let (mut ws, _) = tokio_tungstenite::connect_async(&url)
        .await
        .map_err(|e| format!("{url}: {e}"))?;
    let send = |m: &ClientMsg| Message::Binary(tank_proto::encode(m).into());
    ws.send(send(&ClientMsg::Hello {
        version: PROTOCOL_VERSION,
    }))
    .await
    .map_err(|e| e.to_string())?;
    let welcome = loop {
        match ws.next().await {
            Some(Ok(Message::Binary(b))) => match tank_proto::decode::<ServerMsg>(&b) {
                Ok(ServerMsg::Welcome(w)) => break *w,
                Ok(ServerMsg::Error { message, .. }) => return Err(message),
                Ok(_) => continue,
                Err(e) => return Err(format!("undecodable message: {e}")),
            },
            Some(Ok(_)) => continue,
            Some(Err(e)) => return Err(e.to_string()),
            None => return Err("connection closed during handshake".into()),
        }
    };
    ws.send(send(&ClientMsg::Subscribe(Viewport {
        x0: 0,
        y0: 0,
        x1: welcome.world.width,
        y1: welcome.world.height,
        lod,
    })))
    .await
    .map_err(|e| e.to_string())?;
    Ok((ws, welcome))
}

#[derive(Default, Clone, Copy)]
struct Day {
    births: u32,
    hunger: u32,
    violence: u32,
    old_age: u32,
    gives: u32,
    attacks: u32,
}

impl Day {
    fn add(&mut self, f: &Frame) {
        for e in &f.events {
            match e.kind {
                WireEventKind::Born { .. } => self.births += 1,
                WireEventKind::Died { cause, .. } => match cause {
                    Cause::Hunger => self.hunger += 1,
                    Cause::Violence => self.violence += 1,
                    Cause::OldAge => self.old_age += 1,
                },
                WireEventKind::Gave { .. } => self.gives += 1,
                WireEventKind::Attacked { .. } => self.attacks += 1,
                _ => {}
            }
        }
    }
}

fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub async fn tail(url: &str) -> Result<(), String> {
    let (mut ws, welcome) = connect(url, Lod::Aggregate).await?;
    let ticks_per_day = welcome.calendar.ticks_per_day as u64;
    eprintln!(
        "watching {} ({}x{}), Ctrl-C to stop",
        welcome.run_name, welcome.world.width, welcome.world.height
    );
    let mut last: Option<Frame> = None;
    let mut cur_day = Day::default();
    let mut per_day = Day::default();
    let mut day_index = u64::MAX;
    let mut notable = Notable::default();
    let mut redraw = tokio::time::interval(Duration::from_secs(1));
    let mut out = std::io::stderr();
    loop {
        tokio::select! {
            m = ws.next() => {
                let Some(Ok(m)) = m else {
                    let _ = writeln!(out);
                    return Err("connection closed".into());
                };
                let Message::Binary(b) = m else { continue };
                match tank_proto::decode::<ServerMsg>(&b) {
                    Ok(ServerMsg::Frame(f)) => {
                        let d = f.tick / ticks_per_day;
                        if d != day_index {
                            if day_index != u64::MAX {
                                // Spread the finished span evenly over the days it covered.
                                let days = (d - day_index).max(1) as u32;
                                per_day = Day {
                                    births: cur_day.births / days,
                                    hunger: cur_day.hunger / days,
                                    violence: cur_day.violence / days,
                                    old_age: cur_day.old_age / days,
                                    gives: cur_day.gives / days,
                                    attacks: cur_day.attacks / days,
                                };
                            }
                            cur_day = Day::default();
                            day_index = d;
                        }
                        cur_day.add(&f);
                        notable.add(&f);
                        last = Some(*f);
                    }
                    Ok(ServerMsg::Shutdown { message }) => {
                        let _ = writeln!(out, "\r\x1b[2K{message}");
                        return Ok(());
                    }
                    Ok(ServerMsg::Chronicle(entries)) => {
                        for e in entries.iter().filter(|e| e.importance >= tank_proto::observe::Importance::Notable) {
                            let _ = writeln!(out, "\r\x1b[2K❧ {}", e.text);
                        }
                    }
                    Ok(ServerMsg::SpeedChanged { speed }) => {
                        let _ = writeln!(out, "\r\x1b[2Kspeed changed to {}", speed.label());
                    }
                    _ => {}
                }
            }
            _ = redraw.tick() => {
                if let Some(f) = &last {
                    if let Some(line) = notable.flush(f) {
                        let _ = writeln!(out, "\r\x1b[2K{line}");
                    }
                    let _ = write!(
                        out,
                        "\r\x1b[2K{} | {} {:.0} tps | pop {} | per day: {} born, died {} hunger / {} violence / {} old age, {} gifts, {} blows",
                        f.date.prose(),
                        f.speed.label(),
                        f.tps,
                        thousands(f.population as u64),
                        per_day.births,
                        per_day.hunger,
                        per_day.violence,
                        per_day.old_age,
                        per_day.gives,
                        per_day.attacks,
                    );
                    let _ = out.flush();
                }
            }
        }
    }
}

/// Collects notable happenings and prints them at most every few seconds.
#[derive(Default)]
struct Notable {
    killed: u32,
    migrants: u32,
    plenty: Vec<&'static str>,
    last_flush: Option<Instant>,
}

impl Notable {
    fn add(&mut self, f: &Frame) {
        for e in &f.events {
            match e.kind {
                WireEventKind::Died {
                    cause: Cause::Violence,
                    ..
                } => self.killed += 1,
                WireEventKind::Migrant { .. } => self.migrants += 1,
                WireEventKind::PlentyBegan => self.plenty.push("The Age of Plenty began."),
                WireEventKind::PlentyEnded => self.plenty.push("The Age of Plenty ended."),
                _ => {}
            }
        }
    }

    fn flush(&mut self, f: &Frame) -> Option<String> {
        if self
            .last_flush
            .is_some_and(|t| t.elapsed() < Duration::from_secs(5))
            && self.plenty.is_empty()
        {
            return None;
        }
        let mut parts: Vec<String> = self.plenty.drain(..).map(str::to_owned).collect();
        if self.killed > 0 {
            parts.push(format!("{} killed in fights", self.killed));
        }
        if self.migrants > 0 {
            parts.push(format!("{} migrants came ashore", self.migrants));
        }
        self.killed = 0;
        self.migrants = 0;
        self.last_flush = Some(Instant::now());
        (!parts.is_empty()).then(|| format!("{}: {}", f.date.prose(), parts.join("; ")))
    }
}

pub async fn dump(url: &str, seconds: Option<u64>, out: Option<&Path>) -> Result<(), String> {
    let (mut ws, welcome) = connect(url, Lod::Bodies).await?;
    let mut w: Box<dyn Write> = match out {
        Some(p) => Box::new(std::io::BufWriter::new(
            std::fs::File::create(p).map_err(|e| format!("{}: {e}", p.display()))?,
        )),
        None => Box::new(std::io::stdout().lock()),
    };
    let line = |w: &mut Box<dyn Write>, m: &ServerMsg| -> Result<(), String> {
        serde_json::to_writer(&mut *w, m).map_err(|e| e.to_string())?;
        writeln!(w).map_err(|e| e.to_string())
    };
    line(&mut w, &ServerMsg::Welcome(Box::new(welcome)))?;
    let started = Instant::now();
    let deadline = seconds.map(|s| started + Duration::from_secs(s));
    let mut count = 1u64;
    let mut bytes = 0u64;
    loop {
        let remaining = deadline.map(|d| d.saturating_duration_since(Instant::now()));
        if remaining.is_some_and(|r| r.is_zero()) {
            break;
        }
        let next = match remaining {
            Some(r) => match tokio::time::timeout(r, ws.next()).await {
                Ok(m) => m,
                Err(_) => break,
            },
            None => ws.next().await,
        };
        let Some(Ok(m)) = next else { break };
        let Message::Binary(b) = m else { continue };
        bytes += b.len() as u64;
        let msg: ServerMsg = tank_proto::decode(&b).map_err(|e| format!("decode: {e}"))?;
        line(&mut w, &msg)?;
        count += 1;
        if matches!(msg, ServerMsg::Shutdown { .. }) {
            break;
        }
    }
    w.flush().map_err(|e| e.to_string())?;
    let secs = started.elapsed().as_secs_f64();
    eprintln!(
        "dumped {count} messages; {} bytes on the wire in {secs:.1}s ({:.1} KB/s)",
        thousands(bytes),
        bytes as f64 / secs / 1000.0
    );
    Ok(())
}

/// `tank-cli family`: walk a body's descendants on a running tank, using the server's
/// records of the living and the remembered dead. Prints living descendants by generation.
pub async fn family(url: &str, root: u64) -> Result<(), String> {
    let (mut ws, _) = connect(url, Lod::Aggregate).await?;
    let send = |m: &ClientMsg| Message::Binary(tank_proto::encode(m).into());
    let inspect = async |ws: &mut Ws, id: u64| -> Result<Option<tank_proto::BodyDetail>, String> {
        ws.send(send(&ClientMsg::Inspect { id }))
            .await
            .map_err(|e| e.to_string())?;
        loop {
            match ws.next().await {
                Some(Ok(Message::Binary(b))) => match tank_proto::decode::<ServerMsg>(&b) {
                    Ok(ServerMsg::Inspect(d)) if d.id == id => return Ok(Some(*d)),
                    Ok(ServerMsg::InspectMissing { id: m }) if m == id => return Ok(None),
                    Ok(_) => continue,
                    Err(e) => return Err(format!("decode: {e}")),
                },
                Some(Ok(_)) => continue,
                Some(Err(e)) => return Err(e.to_string()),
                None => return Err("connection closed".into()),
            }
        }
    };
    let Some(first) = inspect(&mut ws, root).await? else {
        return Err(format!("the server has no record of body {root}"));
    };
    let name = tank_proto::names::full(first.id, first.lineage_root);
    println!(
        "{name} (id {root}): {}, {} children",
        if first.alive { "alive" } else { "dead" },
        first.children
    );
    let mut frontier = vec![first];
    let mut generation = 0;
    let (mut living_total, mut forgotten) = (0usize, 0usize);
    let mut seen = std::collections::BTreeSet::from([root]);
    while !frontier.is_empty() {
        generation += 1;
        let mut next = Vec::new();
        let (mut living, mut dead) = (Vec::new(), 0usize);
        for d in &frontier {
            for r in &d.family {
                if r.relation != tank_proto::Relation::Child || !seen.insert(r.id) {
                    continue;
                }
                match inspect(&mut ws, r.id).await? {
                    Some(c) => {
                        if c.alive {
                            living.push(c.id);
                        } else {
                            dead += 1;
                        }
                        next.push(c);
                    }
                    None => forgotten += 1,
                }
            }
        }
        if living.is_empty() && dead == 0 {
            break;
        }
        living_total += living.len();
        println!(
            "generation {generation}: {} living, {dead} dead{}",
            living.len(),
            if living.is_empty() {
                String::new()
            } else {
                format!(
                    " (ids {})",
                    living
                        .iter()
                        .take(12)
                        .map(|i| i.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                ) + if living.len() > 12 { ", …" } else { "" }
            }
        );
        frontier = next;
    }
    println!(
        "{living_total} living descendants{}",
        if forgotten > 0 {
            format!(
                "; {forgotten} children the server no longer remembers (their lines are not followed)"
            )
        } else {
            String::new()
        }
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(ws_url("ws://127.0.0.1:7070"), "ws://127.0.0.1:7070/ws");
        assert_eq!(ws_url("127.0.0.1:7070"), "ws://127.0.0.1:7070/ws");
        assert_eq!(ws_url("ws://h:1/ws"), "ws://h:1/ws");
    }

    #[test]
    fn grouping() {
        assert_eq!(thousands(2341), "2,341");
        assert_eq!(thousands(12), "12");
        assert_eq!(thousands(1_000_000), "1,000,000");
    }
}
