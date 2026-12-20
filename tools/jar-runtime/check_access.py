#!/usr/bin/env python3
"""Проверка прав WASI, SDK, Bukkit и Fabric на отдельных мирах без Java."""
import argparse
from collections import Counter
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import threading
import time

from check_libraries import check
from check_server import Check, configure, digest, require, stop_server

HTTP_PORT = 26980  # Этот же адрес в собственных тестовых JAR и access-probe.
FILES = {'maps', 'books'}
WEB = {'weather', 'webhook'}
WASM = 'access-probe'
JARS = ('mods/ModFiles.jar', 'mods/ModHttp.jar', 'mods/Outside.jar',
        'plugins/PluginFiles.jar', 'plugins/PluginHttp.jar')
# Последние два поля задают эталон отдельно от логики разбора правил в сервере.
CASES = (
    ('closed', 'plugins', '', '', set(), set()),
    ('only-http', 'plugins', '*', '', WEB | {WASM}, set()),
    ('only-files', 'plugins', '', '*:shared', set(), FILES | {WASM}),
    ('named', 'plugins', 'bukkit/webhook,plugin/access-probe', 'fabric/maps:shared,access-probe:shared',
     {'webhook', WASM}, {'maps', WASM}),
    ('wrong-kind', 'modules', 'plugin/access-probe,bukkit/weather', 'plugin/access-probe:shared,fabric/books:shared',
     set(), set()),
    ('module', 'modules', 'weather,module/access-probe', 'bukkit/books:shared,module/access-probe:shared',
     {'weather', WASM}, {'books', WASM}),
    ('all', 'plugins', '*', '*:shared=vault', WEB | {WASM}, FILES | {WASM}),
)


class Receiver(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def request_data(self):
        size = int(self.headers.get('Content-Length', 0))
        data = self.rfile.read(min(size, 128))
        self.server.observed.append((self.command, self.path, data))
        status, response = 400, b'bad request'
        if self.path in ('/weather', '/webhook'):
            if self.command == 'GET' and data == b'':
                status, response = 200, b'mcsa-test-reply'
            elif self.command == 'POST' and data == b'mcsa-test-reply':
                status, response = 201, b'saved'
        if self.path == '/sdk' and self.command in ('PUT', 'POST') and data == b'mcsa-test-output':
            status, response = 200, b'sdk'
        self.send_response(status)
        self.send_header('Content-Length', str(len(response)))
        self.end_headers()
        self.wfile.write(response)

    do_GET = do_PUT = do_POST = request_data


def verify_calls(calls, web, copies):
    expected = []
    for owner in web:
        if owner == WASM:
            expected += [('PUT', '/sdk', b'mcsa-test-output'), ('POST', '/sdk', b'mcsa-test-output')]
        else:
            expected += [('GET', '/' + owner, b''), ('POST', '/' + owner, b'mcsa-test-reply')]
    expected *= copies
    # В SDK запрос асинхронный. Учитываем доставку уже после enable().
    deadline = time.monotonic() + 5
    while len(calls) < len(expected) and time.monotonic() < deadline:
        time.sleep(.025)
    require(Counter(calls) == Counter(expected), f'запросы — {calls!r}, ожидались {expected!r}')


def verify_wasm(text, web, files, copies):
    results = re.findall(r'MCSA_ACCESS_(\w+)=(\w+)', text)
    expected = {'START', 'DONE', 'SHARED', 'CREATE', 'WRITE', 'REREAD', 'DELETE', 'SDK_SHARED',
                'PRIVATE', 'TRAVERSAL', 'PARENT', 'SYMLINK', 'UDP', 'TCP', 'DNS', 'HTTP_FIRST', 'HTTP_NEXT'}
    require(Counter(key for key, _ in results) == Counter({key: copies for key in expected}), 'вывод WASM')
    for key, value in results:
        allowed = key in ('START', 'DONE')
        if key in ('UDP', 'TCP', 'DNS', 'HTTP_FIRST', 'HTTP_NEXT'):
            allowed = WASM in web
        if key in ('SHARED', 'CREATE', 'WRITE', 'REREAD', 'DELETE', 'SDK_SHARED'):
            allowed = WASM in files
        if allowed:
            require(value == 'OK', f'{key} — нет доступа ({value})')
        else:
            require(value in ('DENIED', 'NOT_FOUND', 'REJECTED', 'SKIPPED', 'ERROR'),
                    f'{key} — ожидался отказ ({value})')


def verify_files(work, shared):
    for folder in (shared, work/'private'):
        require((folder/'seed.txt').read_bytes() == b'mcsa-test-seed', 'исходный файл изменился')
    require(sorted(p.name for p in shared.iterdir()) == ['outside', 'seed.txt'], 'остались файлы в общей папке')
    require((shared/'outside').is_symlink(), 'ссылка удалена')
    require([p.name for p in (work/'private').iterdir()] == ['seed.txt'], 'запись в соседнюю папку')


def verify(log, web, files, copies):
    text = log.read_text(encoding='utf-8')
    require('panicked at' not in text and 'MCSA_OUTSIDE' not in text, log.name)
    verify_wasm(text, web, files, copies)
    for name in WEB:
        require(text.count(f'MCSA_HTTP/{name}/201/saved') == (copies if name in web else 0), name)
    for name in FILES:
        require(text.count(f'MCSA_FILE/{name}/Юникод/{name}') == (copies if name in files else 0), name)


def run(args, work, case, port, calls, report):
    name, kind, network, folders, web, files = case
    shared = work/('vault' if name == 'all' else 'shared')
    for path in (work/'config', work/'plugins', work/'mods', work/'empty-path', work/'private', shared):
        path.mkdir()
    for path in (shared, work/'private'):
        (path/'seed.txt').write_bytes(b'mcsa-test-seed')
    (shared/'outside').symlink_to('../private', target_is_directory=True)
    env = configure(work, port)
    with (work/'config/mcsa.properties').open('a', encoding='utf-8') as config:
        config.write('plugin-network-hosts=access-probe:api.example.org\n')
        if network:
            config.write(f'plugin-network-full={network}\n')
        if folders:
            config.write(f'plugin-folders-full={folders}\n')
    for item in JARS:
        shutil.copyfile(args.jars/Path(item).name, work/item)
    plugin = work/kind/WASM
    plugin.mkdir(parents=True)
    manifest = Path(__file__).resolve().parents[2]/'plugins-examples/access-probe/plugin.toml'
    shutil.copyfile(manifest, plugin/'plugin.toml')
    shutil.copyfile(args.wasm, plugin/'access_probe.wasm')
    (plugin/'config.toml').write_text('loopback = true', encoding='utf-8')
    proof = name + '-check'
    check(args.binary, work, env, args.output, report, proof, 0,
          *(f'OK  {item}' for item in JARS), 'Перевод прошли 5 из 5')
    require(not calls and 'MCSA_' not in (args.output/f'{proof}.log').read_text(encoding='utf-8'),
            'проверка запустила обработчики')
    verify_files(work, shared)
    log = args.output/f'{name}.log'
    with log.open('wb') as stream:
        server = subprocess.Popen([args.binary], cwd=work, env=env, stdin=subprocess.PIPE, stdout=stream,
                                  stderr=subprocess.STDOUT, text=True, start_new_session=True)
    session = Check(server, report, log)
    loaded = sorted(files | web | {WASM})
    try:
        session.wait_log('Готово (', timeout=120)
        for copies in (1, 2):
            if copies == 2:
                for owner in loaded:
                    result = f'перезагружено: {WASM}' if owner == WASM else f'перезагружен {owner}'
                    session.console('plugman reload ' + owner, result)
            session.console('plugman list', f'Загружено ({len(loaded)})', *loaded)
            verify(log, web, files, copies)
            verify_calls(calls, web, copies)
            verify_files(work, shared)
            report['checks'].append(f'{name} — запуск {copies}, права на файлы и сеть')
    finally:
        report[name] = dict(stop=stop_server(server), exit=server.returncode)
    require(report[name] == dict(stop='stop-and-stdin-eof', exit=0), f'остановка {name}')
    verify(log, web, files, 2)
    verify_calls(calls, web, 2)
    verify_files(work, shared)
    report[name].update(loaded=loaded, http=len(calls))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ('binary', 'jars', 'wasm', 'output'):
        parser.add_argument('--' + key, type=Path, required=True)
    parser.add_argument('--port', type=int, default=26981)
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    ports = set(range(args.port, args.port + len(CASES)))
    require(min(ports) >= 1024 and max(ports) < 65536 and not ports & {25565, 25566, 25567, HTTP_PORT},
            'порты для изолированных проверок')
    args.output.mkdir(parents=True, exist_ok=False)
    report = dict(sha256=digest(args.binary), wasm=digest(args.wasm), checks=[], commands=[])
    with ThreadingHTTPServer(('127.0.0.1', HTTP_PORT), Receiver) as http:
        http.observed = []
        server_thread = threading.Thread(target=http.serve_forever, daemon=True)
        server_thread.start()
        try:
            for index, case in enumerate(CASES):
                with tempfile.TemporaryDirectory(prefix='mcsa-access-') as name:
                    http.observed.clear()
                    run(args, Path(name), case, args.port + index, http.observed, report)
                    print(case[0], 'OK', flush=True)
        finally:
            http.shutdown()
            server_thread.join()
            (args.output/'result.json').write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding='utf-8')


if __name__ == '__main__':
    main()
