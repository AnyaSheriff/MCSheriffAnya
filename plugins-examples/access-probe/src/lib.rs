//! Проверка разрешений при запуске на тестовом сервере.
//! В журнал попадают только метки результата, без содержимого файлов и адресов.

use mcsa_sdk::{Plugin, bindings::mcsa::api::https, export_plugin, info, storage};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, ToSocketAddrs, UdpSocket};

const SEED: &[u8] = b"mcsa-test-seed";
const OUTPUT: &str = "shared/from-wasm.txt";
const PAYLOAD: &[u8] = b"mcsa-test-output";

struct AccessProbe;

fn mark(key: &str, value: &str) {
    info(&format!("MCSA_ACCESS_{key}={value}"));
}

fn error(e: &io::Error) -> &'static str {
    match e.kind() {
        io::ErrorKind::PermissionDenied => "DENIED",
        io::ErrorKind::ReadOnlyFilesystem => "READ_ONLY",
        io::ErrorKind::NotFound => "NOT_FOUND",
        io::ErrorKind::AlreadyExists => "EXISTS",
        io::ErrorKind::Unsupported => "UNSUPPORTED",
        io::ErrorKind::AddrNotAvailable => "UNAVAILABLE",
        _ => "ERROR",
    }
}

// Любое успешное чтение, даже чужих байтов, означает доступ к файлу.
fn check_file(path: &str, expected: &[u8]) -> &'static str {
    let mut bytes = Vec::new();
    let result = File::open(path).and_then(|file| file.take(expected.len() as u64 + 1).read_to_end(&mut bytes));
    match result {
        Ok(_) if bytes == expected => "OK",
        Ok(_) => "MISMATCH",
        Err(e) => error(&e),
    }
}

fn round_trip(seed_ok: bool) {
    let mut create = "SKIPPED";
    let mut write = "SKIPPED";
    let mut reread = "SKIPPED";
    let mut delete = "SKIPPED";
    if seed_ok {
        // Не трогаем оставшийся от предыдущего запуска или чужой файл.
        match File::create_new(OUTPUT) {
            Err(e) => create = error(&e),
            Ok(mut file) => {
                create = "OK";
                let result = file.write_all(PAYLOAD).and_then(|()| file.flush());
                drop(file);
                match result {
                    Ok(()) => {
                        write = "OK";
                        reread = check_file(OUTPUT, PAYLOAD);
                    }
                    Err(e) => write = error(&e),
                }
                delete = match fs::remove_file(OUTPUT) {
                    Ok(()) => "OK",
                    Err(e) => error(&e),
                };
            }
        }
    }
    mark("CREATE", create);
    mark("WRITE", write);
    mark("REREAD", reread);
    mark("DELETE", delete);
}

fn bound(address: io::Result<SocketAddr>) -> &'static str {
    match address {
        Ok(addr) if addr.ip().is_loopback() && addr.port() != 0 => "OK",
        Ok(_) => "MISMATCH",
        Err(e) => error(&e),
    }
}

fn localhost() -> &'static str {
    let mut addresses = match ("localhost", 0).to_socket_addrs() {
        Ok(addrs) => addrs,
        Err(e) => return error(&e),
    };
    let Some(first) = addresses.next() else { return "EMPTY" };
    if first.ip().is_loopback() && addresses.all(|a| a.ip().is_loopback()) { "OK" }
    else { "NON_LOOPBACK" }
}

impl Plugin for AccessProbe {
    fn enable() {
        mark("START", "OK");
        let shared = check_file("shared/seed.txt", SEED);
        mark("SHARED", shared);
        round_trip(shared == "OK");
        for (key, path) in [
            ("PRIVATE", "private/seed.txt"),
            ("TRAVERSAL", "shared/../private/seed.txt"),
            ("PARENT", "../private/seed.txt"),
            ("SYMLINK", "shared/outside/seed.txt"),
        ] {
            mark(key, check_file(path, SEED));
        }
        // У API хранилища нет аналога create_new. Через него только читаем.
        mark("SDK_SHARED", match storage::read("@shared/seed.txt") {
            Ok(Some(bytes)) if bytes == SEED => "OK",
            Ok(Some(_)) => "MISMATCH",
            Ok(None) => "NOT_FOUND",
            Err(_) => "REJECTED",
        });

        // Порт выбирает ОС. Не подключаемся и не отправляем пакетов.
        let local = (Ipv4Addr::LOCALHOST, 0);
        mark("UDP", bound(UdpSocket::bind(local).and_then(|s| s.local_addr())));
        mark("TCP", bound(TcpListener::bind(local).and_then(|s| s.local_addr())));
        mark("DNS", localhost());
        // Тест сам создаёт этот точный конфиг и открывает локальный приёмник.
        if storage::config("loopback = false").as_deref() == Ok("loopback = true") {
            for (method, key) in [("PUT","HTTP_FIRST"), ("POST","HTTP_NEXT")] {
                let sent = https::start(method, "http://127.0.0.1:26980/sdk", PAYLOAD);
                mark(key, if sent.is_ok() { "OK" } else { "REJECTED" });
            }
        }
        mark("DONE", "OK");
    }
}

export_plugin!(AccessProbe);
