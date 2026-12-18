use super::*;
use anyhow::{Context, Result};
use rusterm_sftp_engine::Files;
use rusterm_ssh_engine::{AuthMethod, Config, Disconnect, KeepAliveConfig, SshError, SshSession};
use rusterm_terminal::Size;
use std::time::Duration;

async fn connect(
    profile: Profile,
    secret: String,
    pin: Option<String>,
    tx: &Sender<Event>,
) -> Result<SshSession> {
    profile.validate()?;
    let config = |fingerprint| Config {
        host: profile.host.clone(),
        port: profile.port,
        username: profile.user.clone(),
        fingerprint,
        connect_timeout: Duration::from_secs(12),
        auth_timeout: Duration::from_secs(25),
        keep_alive_cfg: KeepAliveConfig {
            interval: Duration::from_secs(20),
            max_attempts: 3,
        },
        auth: match &profile.key {
            None => AuthMethod::WithPassword {
                password: secret.clone(),
            },
            Some(path) => AuthMethod::PrivateKey {
                path: path.clone(),
                passphrase: (!secret.is_empty()).then(|| secret.clone()),
            },
        },
    };
    match SshSession::connect(config(pin)).await {
        Err(SshError::UnknownHost(key)) => {
            let (reply, decision) = oneshot::channel();
            tx.send(Event::Verify(key.clone(), reply))
                .await
                .map_err(|_| anyhow::anyhow!("Вкладка закрыта"))?;
            decision.await.context("Ключ не подтверждён")?;
            Ok(SshSession::connect(config(Some(key))).await?)
        }
        result => Ok(result?),
    }
}

pub async fn run(
    profile: Profile,
    secret: String,
    pin: Option<String>,
    rx: Receiver<Input>,
    jobs: Receiver<Job>,
    tx: Sender<Event>,
    stop: CancellationToken,
) -> Result<()> {
    let session = tokio::select! {
        _=stop.cancelled()=>return Ok(()),
        result=connect(profile,secret,pin,&tx)=>result?,
    };
    let size = Size::default();
    let mut shell = tokio::select! {
        _ = stop.cancelled() => return Ok(()),
        result = session.open_shell(size.cols,size.rows) => result?,
    };
    if tx.send(Event::Ready).await.is_err() {
        return Ok(());
    }
    let read = async {
        while let Some(data) = shell.output.read().await {
            if tx.send(Event::Output(data.to_vec())).await.is_err() {
                break;
            }
        }
        Ok(())
    };
    let write = async {
        while let Ok(input) = rx.recv().await {
            match input {
                Input::Data(bytes) => shell.input.write(bytes).await?,
                Input::Resize(size) => shell.input.resize(size.cols, size.rows).await?,
            }
        }
        Ok(())
    };
    let files = file_worker(&session, jobs, &tx, &stop);
    tokio::pin!(files);
    let result = tokio::select! {
        _ = stop.cancelled() => Ok(()),
        result = read => result,
        result = write => result,
        _ = &mut files => {
            let _ = session.disconnect(Disconnect::ByApplication, "Closed").await;
            return Ok(());
        }
    };
    stop.cancel();
    let _ = tokio::time::timeout(Duration::from_secs(3), files).await;
    let _ = tokio::time::timeout(Duration::from_secs(2), shell.input.close()).await;
    let _ = session
        .disconnect(Disconnect::ByApplication, "Closed")
        .await;
    result
}

async fn file_worker(
    session: &SshSession,
    jobs: Receiver<Job>,
    tx: &Sender<Event>,
    stop: &CancellationToken,
) {
    let mut files = None;
    loop {
        let job = tokio::select! {
            biased;
            _ = stop.cancelled()=>return,
            result=jobs.recv()=>match result {Ok(job)=>job,Err(_)=>return},
        };
        let result = {
            let request = async {
                if files.is_none() {
                    files = Some(Files::connect(session).await?);
                }
                let fs = files.as_ref().unwrap();
                let progress = |n, total| {
                    let _ = tx.try_send(Event::Progress(n, total));
                };
                let path = &job.directory;
                match job.action {
                    FileAction::List => {}
                    FileAction::Upload(source) => {
                        fs.upload(path, &source, &job.cancel, progress).await?
                    }
                    FileAction::Download(name, dest) => {
                        fs.download(path, &name, &dest, &job.cancel, progress)
                            .await?
                    }
                    FileAction::CreateDirectory(name) => fs.mkdir(path, &name).await?,
                }
                if stop.is_cancelled() {
                    anyhow::bail!("Сеанс закрыт");
                }
                fs.list(path).await
            };
            tokio::pin!(request);
            tokio::select! {
                _=stop.cancelled()=>{
                    job.cancel.cancel();
                    let _=request.await;
                    return;
                }
                result=&mut request=>result,
            }
        };
        let event = match result {
            Ok(list) => Event::Files(list),
            Err(error) => {
                files = None;
                Event::FileError(format!("{error:#}"))
            }
        };
        if tx.send(event).await.is_err() {
            break;
        }
    }
}
