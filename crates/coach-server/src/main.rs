use std::{env, error::Error, net::Ipv4Addr};

use coach_server::{Options, app};
use tokio::net::TcpListener;

/// Startup builds every router and runs migrations; unoptimized builds need more than the
/// 1 MiB main-thread stack Windows gives, so the server runs on threads with an explicit size.
const STACK_BYTES: usize = 8 * 1024 * 1024;

fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    std::thread::Builder::new()
        .name("coach-server".to_owned())
        .stack_size(STACK_BYTES)
        .spawn(|| {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_stack_size(STACK_BYTES)
                .build()?
                .block_on(serve())
        })?
        .join()
        .map_err(|_| "server thread panicked")?
}

async fn serve() -> Result<(), Box<dyn Error + Send + Sync>> {
    let port = env::var("COACH_PORT")
        .unwrap_or_else(|_| "4330".to_owned())
        .parse::<u16>()?;
    let app = app(Options::from_env()?).await?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    println!("Coach API listening on http://{}", listener.local_addr()?);
    axum::serve(listener, app).await?;
    Ok(())
}
