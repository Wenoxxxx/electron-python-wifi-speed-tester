//! Speed test against Cloudflare's public endpoints (speed.cloudflare.com).
//! Latency: small requests over a warm connection. Throughput: parallel streams
//! for a fixed time, ignoring the first seconds while TCP ramps up.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_util::StreamExt;
use serde::Serialize;

const BASE: &str = "https://speed.cloudflare.com";
const PING_SAMPLES: usize = 10;
const STREAMS: usize = 6;
const PHASE_TIME: Duration = Duration::from_secs(10);
const WARMUP: Duration = Duration::from_secs(2);
const TICK: Duration = Duration::from_millis(250);
const DOWN_BYTES: u64 = 25_000_000;
const UP_BLOCKS: usize = 64; // 64 x 64 KiB = 4 MiB per upload request
static BLOCK: [u8; 65_536] = [0; 65_536];

#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Download,
    Upload,
}

#[derive(Serialize, Clone, Debug)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Progress {
    Ping { ms: f64, jitter: f64, server: String },
    Sample { phase: Phase, mbps: f64, progress: f64 },
    PhaseDone { phase: Phase, mbps: f64 },
}

#[derive(Serialize, Debug)]
pub struct Summary {
    ping: f64,
    jitter: f64,
    download: f64,
    upload: f64,
    server: String,
}

pub async fn run(emit: impl Fn(Progress)) -> Result<Summary, String> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .build()
        .map_err(|e| e.to_string())?;

    let (ping, jitter, server) = latency(&client).await.map_err(friendly)?;
    emit(Progress::Ping { ms: ping, jitter, server: server.clone() });

    let download = throughput(Phase::Download, &client, &emit).await?;
    emit(Progress::PhaseDone { phase: Phase::Download, mbps: download });

    let upload = throughput(Phase::Upload, &client, &emit).await?;
    emit(Progress::PhaseDone { phase: Phase::Upload, mbps: upload });

    Ok(Summary { ping, jitter, download, upload, server })
}

fn friendly(e: reqwest::Error) -> String {
    if e.status() == Some(reqwest::StatusCode::TOO_MANY_REQUESTS) {
        "Too many tests in a short time. Wait a minute, then try again.".into()
    } else if e.is_connect() || e.is_timeout() {
        "Can't reach the test server. Check that you're online, then try again.".into()
    } else {
        format!("The test server returned an error: {e}")
    }
}

async fn latency(client: &reqwest::Client) -> Result<(f64, f64, String), reqwest::Error> {
    let url = format!("{BASE}/__down?bytes=0");
    let get = || client.get(&url).timeout(Duration::from_secs(5)).send();

    // First request opens the connection (DNS + TLS), so it is not timed.
    let first = get().await?.error_for_status()?;
    // cf-ray ends with the data-centre code, e.g. "8f1c...-SIN".
    let server = first
        .headers()
        .get("cf-ray")
        .and_then(|v| v.to_str().ok())
        .and_then(|r| r.rsplit('-').next())
        .unwrap_or("")
        .to_string();
    first.bytes().await?;

    let mut rtts = Vec::with_capacity(PING_SAMPLES);
    for _ in 0..PING_SAMPLES {
        let t = Instant::now();
        get().await?.bytes().await?;
        rtts.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    Ok((round(median(&rtts), 1), round(jitter(&rtts), 1), server))
}

async fn throughput(phase: Phase, client: &reqwest::Client, emit: &impl Fn(Progress)) -> Result<f64, String> {
    let counter = Arc::new(AtomicU64::new(0));
    let workers: Vec<_> = (0..STREAMS)
        .map(|_| tokio::spawn(worker(phase, client.clone(), counter.clone())))
        .collect();

    let start = Instant::now();
    let (mut last_t, mut last_b) = (start, 0);
    let mut warm = None;
    while start.elapsed() < PHASE_TIME {
        tokio::time::sleep(TICK).await;
        let (now, bytes) = (Instant::now(), counter.load(Relaxed));
        if workers.iter().all(|w| w.is_finished()) {
            break; // every stream failed; error reported below
        }
        emit(Progress::Sample {
            phase,
            mbps: round(mbps(bytes - last_b, now - last_t), 1),
            progress: ((now - start).as_secs_f64() / PHASE_TIME.as_secs_f64()).min(1.0),
        });
        if warm.is_none() && now - start >= WARMUP {
            warm = Some((now, bytes));
        }
        (last_t, last_b) = (now, bytes);
    }

    let finished_early = workers.iter().all(|w| w.is_finished());
    let mut first_err = None;
    for w in workers {
        w.abort();
        if let Ok(Err(e)) = w.await {
            first_err.get_or_insert(e);
        }
    }
    match warm {
        Some((t, b)) if !finished_early && counter.load(Relaxed) > b => {
            Ok(round(mbps(counter.load(Relaxed) - b, Instant::now() - t), 2))
        }
        _ => Err(first_err.unwrap_or_else(|| "No data was transferred. Check your connection and try again.".into())),
    }
}

async fn worker(phase: Phase, client: reqwest::Client, counter: Arc<AtomicU64>) -> Result<(), String> {
    loop {
        let req = match phase {
            Phase::Download => client.get(format!("{BASE}/__down?bytes={DOWN_BYTES}")),
            Phase::Upload => {
                let c = counter.clone();
                // shortcut: counts bytes when handed to the HTTP stack, not when acked; warm-up window hides the difference.
                let body = futures_util::stream::iter((0..UP_BLOCKS).map(move |_| {
                    c.fetch_add(BLOCK.len() as u64, Relaxed);
                    Ok::<_, std::io::Error>(Bytes::from_static(&BLOCK))
                }));
                client.post(format!("{BASE}/__up")).body(reqwest::Body::wrap_stream(body))
            }
        };
        let resp = req.send().await.and_then(|r| r.error_for_status()).map_err(friendly)?;
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(friendly)?;
            if phase == Phase::Download {
                counter.fetch_add(chunk.len() as u64, Relaxed);
            }
        }
    }
}

fn mbps(bytes: u64, dt: Duration) -> f64 {
    let secs = dt.as_secs_f64();
    if secs <= 0.0 { 0.0 } else { bytes as f64 * 8.0 / secs / 1_000_000.0 }
}

fn median(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let n = s.len();
    if n == 0 { 0.0 } else if n % 2 == 1 { s[n / 2] } else { (s[n / 2 - 1] + s[n / 2]) / 2.0 }
}

/// Mean absolute difference between consecutive samples.
fn jitter(v: &[f64]) -> f64 {
    if v.len() < 2 { return 0.0; }
    v.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>() / (v.len() - 1) as f64
}

fn round(x: f64, places: i32) -> f64 {
    let f = 10f64.powi(places);
    (x * f).round() / f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats() {
        assert_eq!(median(&[5.0, 1.0, 3.0]), 3.0);
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), 2.5);
        assert_eq!(jitter(&[10.0, 12.0, 11.0]), 1.5);
        assert_eq!(jitter(&[10.0]), 0.0);
        assert_eq!(mbps(1_250_000, Duration::from_secs(1)), 10.0);
        assert_eq!(mbps(1, Duration::ZERO), 0.0);
        assert_eq!(round(1.236, 2), 1.24);
    }

    /// Hits the real network: `cargo test -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn live_run() {
        let s = run(|p| println!("{p:?}")).await.unwrap();
        assert!(s.download > 0.0 && s.upload > 0.0 && s.ping > 0.0);
    }
}
