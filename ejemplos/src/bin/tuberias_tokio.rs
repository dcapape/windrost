//! Named pipes with `tokio`, unmodified: many clients at once, messages, timeouts and closes. It
//! must give the same on Windows and on windrost.

use std::io::{ErrorKind, Result};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, PipeMode, ServerOptions,
};
use tokio::time::{sleep, timeout};

const BUSY: i32 = 231;

async fn open(name: &str) -> NamedPipeClient {
    loop {
        match ClientOptions::new().open(name) {
            Ok(client) => return client,
            Err(error) if error.raw_os_error() == Some(BUSY) => {
                sleep(Duration::from_millis(10)).await;
            }
            Err(error) => panic!("no se puede abrir: {error}"),
        }
    }
}

/// Returns what arrives, in uppercase, until the client leaves.
async fn serve(mut pipe: NamedPipeServer) -> Result<usize> {
    let (mut buffer, mut total) = ([0; 512], 0);
    loop {
        let count = pipe.read(&mut buffer).await?;
        if count == 0 {
            return Ok(total);
        }
        total += count;
        pipe.write_all(&buffer[..count].to_ascii_uppercase())
            .await?;
    }
}

/// The server from the `tokio` documentation: there is always an instance waiting.
async fn many() -> Result<()> {
    const NAME: &str = r"\\.\pipe\mi-os-tokio";
    const CLIENTS: usize = 20;
    let mut next = ServerOptions::new()
        .first_pipe_instance(true)
        .create(NAME)?;
    let again = ServerOptions::new().first_pipe_instance(true).create(NAME);
    println!("dos primeras: {:?}", again.map(drop).map_err(|e| e.kind()));
    let clients: Vec<_> = (0..CLIENTS)
        .map(|index| {
            tokio::spawn(async move {
                let mut client = open(NAME).await;
                let mut correct = 0;
                for round in 0..10 {
                    let text = format!("cliente {index} vuelta {round} ").repeat(20);
                    client.write_all(text.as_bytes()).await.unwrap();
                    let mut answer = vec![0; text.len()];
                    client.read_exact(&mut answer).await.unwrap();
                    correct += (answer == text.to_ascii_uppercase().as_bytes()) as u32;
                }
                correct
            })
        })
        .collect();
    let mut servers = Vec::new();
    for _ in 0..CLIENTS {
        next.connect().await?;
        let connected = std::mem::replace(&mut next, ServerOptions::new().create(NAME)?);
        servers.push(tokio::spawn(serve(connected)));
    }
    let (mut correct, mut bytes) = (0, 0);
    for client in clients {
        correct += client.await?;
    }
    for server in servers {
        bytes += server.await??;
    }
    println!("{CLIENTS} clientes, {correct} respuestas bien, {bytes} bytes");
    Ok(())
}

async fn details() -> Result<()> {
    const NAME: &str = r"\\.\pipe\mi-os-tokio-detalles";
    let missing = ClientOptions::new().open(NAME).map(drop);
    println!("no existe: {:?}", missing.map_err(|e| e.raw_os_error()));
    let mut server = ServerOptions::new()
        .pipe_mode(PipeMode::Message)
        .max_instances(1)
        .create(NAME)?;
    let waited = timeout(Duration::from_millis(50), server.connect()).await;
    println!("nadie: {}", waited.is_err());
    let mut client = ClientOptions::new()
        .pipe_mode(PipeMode::Message)
        .open(NAME)?;
    server.connect().await?;
    let busy = ClientOptions::new().open(NAME).map(drop);
    println!("ocupada: {:?}", busy.map_err(|e| e.raw_os_error()));
    let info = server.info()?;
    println!("{:?} {:?} {}", info.mode, info.end, info.max_instances);
    let info = client.info()?;
    println!("{:?} {:?} {}", info.mode, info.end, info.max_instances);

    // Messages are not joined together.
    client.write_all(b"uno").await?;
    client.write_all(b"dos").await?;
    let mut buffer = [0; 32];
    for _ in 0..2 {
        let count = server.read(&mut buffer).await?;
        println!("{:?}", String::from_utf8_lossy(&buffer[..count]));
    }
    Ok(())
}

async fn endings() -> Result<()> {
    const NAME: &str = r"\\.\pipe\mi-os-tokio-cierres";
    let mut server = ServerOptions::new().max_instances(1).create(NAME)?;
    let mut client = ClientOptions::new().open(NAME)?;
    server.connect().await?;
    let mut buffer = [0; 32];
    // Whoever sends a lot waits for whoever reads slowly.
    let writer = tokio::spawn(async move {
        client.write_all(&vec![b'x'; 300_000]).await?;
        client.flush().await?;
        Ok::<_, std::io::Error>(client)
    });
    let mut total = 0;
    let mut large = vec![0; 40_000];
    while total < 300_000 {
        sleep(Duration::from_millis(2)).await;
        total += server.read(&mut large).await?;
    }
    println!("grande: {total}");
    let mut client = writer.await??;

    // A timeout that expires, and the server disconnecting.
    let waited = timeout(Duration::from_millis(50), client.read(&mut buffer)).await;
    println!("sin respuesta: {}", waited.is_err());
    server.write_all(b"tarde").await?;
    let count = client.read(&mut buffer).await?;
    println!("{:?}", String::from_utf8_lossy(&buffer[..count]));
    server.disconnect()?;
    let result = client.read(&mut buffer).await;
    println!("cortada: {:?}", result.map_err(|e| e.raw_os_error()));
    drop(client);
    let client = async {
        sleep(Duration::from_millis(30)).await;
        ClientOptions::new().open(NAME)
    };
    let (connected, client) = tokio::join!(server.connect(), client);
    connected?;
    drop(client?);
    // `mio` always has a read in progress, and the previous one ended with the disconnection.
    let result = server.read(&mut buffer).await;
    println!("la de antes: {:?}", result.map_err(|e| e.raw_os_error()));
    let result = server.read(&mut buffer).await;
    println!("se ha ido: {:?}", result.map_err(|e| e.raw_os_error()));
    let result = server.write_all(b"x").await;
    let kind = result.map_err(|e| e.kind());
    println!(
        "escribirle: {:?} {}",
        kind,
        kind == Err(ErrorKind::BrokenPipe)
    );
    Ok(())
}

#[tokio::main(worker_threads = 3)]
async fn main() -> Result<()> {
    many().await?;
    details().await?;
    endings().await
}
