#!/usr/bin/env python3
"""Изолированная проверка локального образа без публикации портов."""
import argparse
import io
import json
import subprocess
import tarfile
import threading
import time
import uuid


def docker(*args, data=None, timeout=30):
    return subprocess.run(['docker', *args], input=data, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, timeout=timeout, check=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--image', required=True)
    parser.add_argument('--kind', required=True, choices=('plain', 'panel'))
    parser.add_argument('--version', required=True, help='Ожидаемая версия образа')
    args = parser.parse_args()
    root = '/data' if args.kind == 'plain' else '/home/container'
    owner = 10001 if args.kind == 'plain' else 999
    port = 27987 if args.kind == 'plain' else 27988
    name = 'mcsa-ci-' + uuid.uuid4().hex
    marker = 'MCSA_CI_' + uuid.uuid4().hex
    cid = None
    proc = None
    output = bytearray()
    try:
        image = json.loads(docker('image', 'inspect', args.image).stdout)[0]
        label = (image.get('Config', {}).get('Labels') or {}).get('org.opencontainers.image.version')
        if label != args.version:
            raise RuntimeError(f'неверная метка версии: {label!r}')
        image_id = image['Id']
        # Конфигурация попадает только в новый контейнер, без каталогов хоста.
        cid = docker('create', '--name', name, '--network', 'none', '--interactive',
                     '--cpus', '1', '--memory', '768m', '--pids-limit', '256',
                     '--env', f'SERVER_PORT={port}', image_id).stdout.decode().strip()
        files = {
            'config/server.properties': (f'server-port={port}\nserver-ip=0.0.0.0\nonline-mode=false\n'
                'level-type=minecraft\\:flat\nlevel-seed=1\nview-distance=2\nsimulation-distance=2\n'),
            'config/mcsa.properties': ('java-version=26.3\nsend-error-reports=false\nauth-enabled=false\n'
                'offline-license-mode=disabled\nbedrock-port=0\n'),
        }
        archive = io.BytesIO()
        with tarfile.open(fileobj=archive, mode='w') as tar:
            directory = tarfile.TarInfo('config')
            directory.type = tarfile.DIRTYPE
            # Ядро обновляет настройки через временный файл, сохраняя владельца.
            # Оба образа запускаются без root и не могут назначить владельцем root.
            directory.mode = 0o750
            directory.uid = directory.gid = owner
            tar.addfile(directory)
            for path, content in files.items():
                payload = content.encode()
                info = tarfile.TarInfo(path)
                info.mode = 0o640
                info.uid = info.gid = owner
                info.size = len(payload)
                tar.addfile(info, io.BytesIO(payload))
        docker('cp', '--archive', '-', f'{cid}:{root}/', data=archive.getvalue())
        proc = subprocess.Popen(['docker', 'start', '-ai', cid], stdin=subprocess.PIPE,
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT)

        def collect():
            while True:
                chunk = proc.stdout.read1(4096)
                if not chunk:
                    break
                output.extend(chunk)

        reader = threading.Thread(target=collect, daemon=True)
        reader.start()

        def wait_for(variants, seconds=90):
            deadline = time.monotonic() + seconds
            while time.monotonic() < deadline:
                text = output.decode(errors='replace')
                if any(value in text for value in variants):
                    return
                if proc.poll() is not None:
                    break
                time.sleep(0.1)
            raise RuntimeError('нет ожидаемого ответа: ' + ' / '.join(variants))

        def send(command):
            proc.stdin.write((command + '\n').encode())
            proc.stdin.flush()

        wait_for((f'Сервер запущен на *:{port}',))
        wait_for(('Готово (', 'Done ('))
        # Подключение только внутри сетевого пространства контейнера.
        docker('exec', cid, 'timeout', '5', 'bash', '-c',
               f'exec 3<>/dev/tcp/127.0.0.1/{port}', timeout=10)
        send('list')
        wait_for(('players online', 'игроков онлайн', 'игроков в сети'))
        send('say ' + marker)
        wait_for((marker,))
        send('save-all')
        wait_for(('Saved the game', 'Мир сохранён', 'Игра сохранена'))
        send('stop')
        if proc.wait(timeout=45) != 0:
            raise RuntimeError('ошибка завершения присоединения')
        reader.join(timeout=5)
        state = json.loads(docker('inspect', cid).stdout)[0]['State']
        if state['Running'] or state['ExitCode'] != 0 or state['OOMKilled'] or state['Error']:
            raise RuntimeError('контейнер завершился с ошибкой')
        wait_for(('Мир сохранён',), 2)
        # Читаем tar из stdout, не записывая мир на хост.
        saved = docker('cp', f'{cid}:{root}/world/level.dat', '-').stdout
        with tarfile.open(fileobj=io.BytesIO(saved), mode='r:*') as tar:
            if not any(member.isfile() and member.size > 0 for member in tar.getmembers()):
                raise RuntimeError('файл мира пуст')
        print(json.dumps({'pass': True, 'image_id': image_id, 'kind': args.kind,
                          'version': args.version, 'world_saved': True}))
        return 0
    except Exception as exc:
        # Печатаем только известные причины сбоя, без содержимого настроек и логов.
        text = output.decode(errors='replace')
        causes = ('Operation not permitted', 'Permission denied', 'Read-only file system',
                  'Address already in use', 'No such file or directory', 'Invalid argument',
                  'Запуск сервера MCSheriffAnya', 'Загрузка настроек',
                  'Сервер запущен на *:', 'Готово (', 'Done (')
        print(json.dumps({'pass': False, 'error': str(exc),
                          'log_markers': [cause for cause in causes if cause in text],
                          'attach_exit': proc.poll() if proc else None}, ensure_ascii=False))
        return 1
    finally:
        # Удаляем по идентификатору только свой контейнер и его временный том.
        if cid:
            docker('rm', '-f', '-v', cid)
        if proc and proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


if __name__ == '__main__':
    raise SystemExit(main())
