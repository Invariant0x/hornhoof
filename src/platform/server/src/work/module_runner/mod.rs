//! Isolated one-shot JavaScript execution via a disposable worker subprocess.
//! Provides zero ambient environment, a fresh temporary working directory,
//! strict byte/memory/stack/time limits, and immediate cancellation on pause.

mod js;
mod limits;
mod net_policy;
mod web;
mod web_client;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod web_js_tests;
#[cfg(test)]
mod web_tests;

pub use limits::WORKER_ARG;

use app_core::pause;
use limits::{
    EXECUTION_TIMEOUT, MAX_CONCURRENT_RUNS, MAX_WORKER_STDERR_BYTES, MAX_WORKER_STDIN_BYTES,
    MAX_WORKER_STDOUT_BYTES, PAUSED_MESSAGE, SLOT_WAIT_TIMEOUT, TIMEOUT_MESSAGE, WORKER_EXIT_GRACE,
    WorkerErr, WorkerOk, WorkerRequest, WorkerResponse, clamp_timeout, read_bounded_async,
    read_bounded_sync, sanitize_error, serialize_and_validate_input, validate_output_value,
    validate_source,
};
use rand_core::{OsRng, RngCore};
use serde_json::Value;
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::OnceLock,
    time::Duration,
};
use tokio::{
    io::AsyncWriteExt,
    process::{Child, Command},
    sync::{Semaphore, SemaphorePermit},
};

fn concurrency_semaphore() -> &'static Semaphore {
    static SEM: OnceLock<Semaphore> = OnceLock::new();
    SEM.get_or_init(|| Semaphore::new(MAX_CONCURRENT_RUNS))
}

/// Runs arbitrary synchronous JS against a JSON input inside a disposable worker process.
pub async fn execute(source: &str, input: &Value) -> Result<Value, String> {
    execute_with_timeout(source, input, EXECUTION_TIMEOUT).await
}

pub(crate) async fn execute_with_timeout(
    source: &str,
    input: &Value,
    timeout: Duration,
) -> Result<Value, String> {
    let generation = pause::epoch();
    if pause::paused_since(generation) {
        return Err(PAUSED_MESSAGE.into());
    }
    validate_source(source)?;
    serialize_and_validate_input(input)?;

    let effective_timeout = clamp_timeout(timeout);
    let request_bytes = serde_json::to_vec(&WorkerRequest {
        source: source.to_owned(),
        input: input.clone(),
        timeout_ms: effective_timeout.as_millis().min(u64::MAX as u128) as u64,
    })
    .map_err(|_| "Не удалось подготовить запрос для рабочего процесса".to_owned())?;
    if request_bytes.len() > MAX_WORKER_STDIN_BYTES {
        return Err("Размер запроса превышает допустимый предел".into());
    }

    let _permit = acquire_slot(generation).await?;
    let exe_path = resolve_worker_exe()?;
    let sandbox_dir = SandboxDir::create()?;

    if pause::paused_since(generation) {
        return Err(PAUSED_MESSAGE.into());
    }

    let child = spawn_worker(&exe_path, sandbox_dir.path())?;
    run_child(child, request_bytes, effective_timeout, generation).await
}

/// Early entrypoint invoked by `app-server --module-runner-worker` before Tokio or storage init.
pub fn run_worker() -> io::Result<()> {
    let response = execute_worker_request();
    let stdout = io::stdout();
    let mut handle = stdout.lock();
    let payload = match &response {
        Ok(value) => serde_json::to_vec(&WorkerOk { ok: true, value }),
        Err(error) => serde_json::to_vec(&WorkerErr { ok: false, error }),
    }
    .unwrap_or_else(|_| br#"{"ok":false,"error":"Internal serialization error"}"#.to_vec());
    use io::Write;
    let _ = handle.write_all(&payload);
    let _ = handle.flush();
    Ok(())
}

fn execute_worker_request() -> Result<Value, String> {
    let raw = read_bounded_sync(io::stdin().lock(), MAX_WORKER_STDIN_BYTES)?;
    let request: WorkerRequest = serde_json::from_slice(&raw)
        .map_err(|_| "Некорректный формат запроса рабочего процесса".to_owned())?;
    let timeout = clamp_timeout(Duration::from_millis(request.timeout_ms));
    let value = js::run_script(&request.source, &request.input, timeout)?;
    validate_output_value(&value)?;
    Ok(value)
}

async fn acquire_slot(generation: u64) -> Result<SemaphorePermit<'static>, String> {
    let wait = tokio::time::sleep(SLOT_WAIT_TIMEOUT);
    tokio::pin!(wait);
    tokio::select! {
        biased;
        _ = super::wait_paused_since(generation) => Err(PAUSED_MESSAGE.into()),
        _ = &mut wait => Err("Сервер перегружен выполнением скриптов, повторите позже".into()),
        permit = concurrency_semaphore().acquire() => {
            permit.map_err(|_| "Очередь выполнения скриптов недоступна".to_owned())
        }
    }
}

fn spawn_worker(exe_path: &Path, sandbox_dir: &Path) -> Result<Child, String> {
    Command::new(exe_path)
        .arg(WORKER_ARG)
        .env_clear()
        .current_dir(sandbox_dir)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Не удалось запустить рабочий процесс скрипта".to_owned())
}

async fn run_child(
    mut child: Child,
    request_bytes: Vec<u8>,
    timeout: Duration,
    generation: u64,
) -> Result<Value, String> {
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Отсутствует stdin рабочего процесса".to_owned())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Отсутствует stdout рабочего процесса".to_owned())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "Отсутствует stderr рабочего процесса".to_owned())?;

    let write_fut = async move {
        let _ = stdin.write_all(&request_bytes).await;
        let _ = stdin.shutdown().await;
    };
    let stdout_fut = read_bounded_async(stdout, MAX_WORKER_STDOUT_BYTES);
    let stderr_fut = read_bounded_async(stderr, MAX_WORKER_STDERR_BYTES);

    let deadline = tokio::time::sleep(timeout.saturating_add(WORKER_EXIT_GRACE));
    tokio::pin!(deadline);

    let outcome = tokio::select! {
        biased;
        _ = super::wait_paused_since(generation) => Err(PAUSED_MESSAGE.to_owned()),
        _ = &mut deadline => Err(TIMEOUT_MESSAGE.to_owned()),
        res = async {
            let (_, stdout_res, _stderr_res, status_res) =
                tokio::join!(write_fut, stdout_fut, stderr_fut, child.wait());
            let stdout_bytes = stdout_res?;
            let status = status_res
                .map_err(|_| "Не удалось дождаться завершения рабочего процесса".to_owned())?;
            Ok::<(Vec<u8>, std::process::ExitStatus), String>((stdout_bytes, status))
        } => res,
    };

    match outcome {
        Ok((stdout_bytes, status)) => {
            if pause::paused_since(generation) {
                return Err(PAUSED_MESSAGE.into());
            }
            parse_worker_outcome(&stdout_bytes, status)
        }
        Err(msg) => {
            let _ = child.kill().await;
            Err(msg)
        }
    }
}

fn parse_worker_outcome(
    stdout_bytes: &[u8],
    status: std::process::ExitStatus,
) -> Result<Value, String> {
    if stdout_bytes.is_empty() {
        return if status.success() {
            Err("Рабочий процесс завершился без ответа".into())
        } else {
            Err("Рабочий процесс завершился с ошибкой".into())
        };
    }
    let response: WorkerResponse = serde_json::from_slice(stdout_bytes)
        .map_err(|_| "Рабочий процесс вернул некорректный ответ".to_owned())?;
    if !response.ok {
        return Err(sanitize_error(
            response
                .error
                .as_deref()
                .unwrap_or("Ошибка выполнения скрипта"),
        ));
    }
    if !status.success() {
        return Err("Рабочий процесс завершился с ошибкой".into());
    }
    validate_output_value(&response.value)?;
    Ok(response.value)
}

#[cfg(not(any(test, feature = "test-support")))]
fn resolve_worker_exe() -> Result<PathBuf, String> {
    let exe = std::env::current_exe()
        .map_err(|_| "Не удалось определить путь к исполняемому файлу сервера".to_owned())?;
    let canonical = fs::canonicalize(&exe)
        .map_err(|_| "Не удалось проверить исполняемый файл сервера".to_owned())?;
    if !canonical.is_file() {
        return Err("Исполняемый файл сервера недоступен".into());
    }
    Ok(canonical)
}

#[cfg(any(test, feature = "test-support"))]
fn resolve_worker_exe() -> Result<PathBuf, String> {
    let exe = std::env::current_exe()
        .map_err(|_| "Не удалось определить путь к текущему бинарному файлу".to_owned())?;
    let bin_name = if cfg!(windows) {
        "app-server.exe"
    } else {
        "app-server"
    };
    let candidate = if exe.parent().and_then(|p| p.file_name())
        == Some(std::ffi::OsStr::new("deps"))
    {
        exe.parent()
            .and_then(|p| p.parent())
            .map(|p| p.join(bin_name))
            .ok_or_else(|| "Не удалось найти каталог профиля сборки для app-server".to_owned())?
    } else {
        exe
    };
    let canonical = fs::canonicalize(&candidate).map_err(|_| {
        "Соберите app-server перед запуском тестов module_runner (cargo build --offline -p app-server)"
            .to_owned()
    })?;
    if !canonical.is_file() {
        return Err("Найденный app-server не является обычным файлом".into());
    }
    Ok(canonical)
}

struct SandboxDir {
    path: PathBuf,
}

impl SandboxDir {
    fn create() -> Result<Self, String> {
        let base = std::env::temp_dir();
        for _ in 0..8 {
            let mut nonce = [0u8; 16];
            OsRng
                .try_fill_bytes(&mut nonce)
                .map_err(|_| "Не удалось сгенерировать имя временного каталога".to_owned())?;
            let name = format!("hornhoof-mr-{}", hex_bytes(&nonce));
            let path = base.join(name);
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(_) => return Err("Не удалось создать временный каталог песочницы".into()),
            }
        }
        Err("Не удалось создать уникальный временный каталог песочницы".into())
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for SandboxDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}
