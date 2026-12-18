#!/usr/bin/env python3
"""Проверка расположения файлов 26.3 в отдельных временных каталогах."""
import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile


def require(condition, detail):
    if not condition:
        raise AssertionError(detail)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def snapshot(root):
    return {str(p.relative_to(root)): digest(p) for p in root.rglob('*')
            if not p.is_symlink() and p.is_file() and not p.name.startswith('.mcsa-')}


def prepare(base, name, port, legacy=False, world=None, extra=''):
    root = base/name
    (root/'config').mkdir(parents=True)
    (root/'config/mcsa.properties').write_text(
        'java-version=26.3\nsend-error-reports=false\nauth-enabled=false\nauth-premium=false\n'
        'offline-license-mode=disabled\nbedrock-port=0\nprefetch-chunks=0\nconsole-colors=never\n'
        + extra, encoding='utf-8')
    (root/'config/skins.toml').write_text('mojang=false\nely=false\n', encoding='utf-8')
    properties = root/('config/server.properties' if legacy else 'server.properties')
    properties.write_text(
        f'server-ip=127.0.0.1\nserver-port={port}\nonline-mode=false\nwhite-list=false\n'
        'level-type=minecraft:flat\nlevel-seed=1\nview-distance=3\nsimulation-distance=3\n'
        + ('' if world is None else f'level-name={world}\n'), encoding='utf-8')
    return root, properties


class Probe:
    def __init__(self, binary):
        self.binary = binary.resolve()
        self.cases = []

    def launch(self, root, commands=(), reject=None, arguments=()):
        before = snapshot(root) if reject else None
        run = subprocess.run([str(self.binary), *arguments], cwd=root, input='\n'.join([*commands, 'stop', '']),
                             text=True, encoding='utf-8', stdout=subprocess.PIPE,
                             stderr=subprocess.STDOUT, timeout=90,
                             env={'HOME': str(root), 'LANG': 'C.UTF-8', 'PATH': ''})
        text = run.stdout
        require('panicked at' not in text, text)
        if reject:
            require(run.returncode != 0 and 'Готово (' not in text and reject in text, text)
            require(snapshot(root) == before, f'{root.name} при отказе изменились файлы')
        else:
            require(run.returncode == 0 and 'Готово (' in text and 'Мир сохранён' in text, text)
            require('Это место не загружено' not in text and 'Неверный довод команды' not in text, text)
        self.cases.append(root.name)
        return text

    def restart(self, base, port, legacy):
        world = 'world' if legacy else 'Мой мир'
        root, properties = prepare(base, 'legacy' if legacy else 'fresh', port, legacy, 'Arena' if legacy else world)
        op = root/'ops.json'
        op.write_bytes(b'[\n]\n')
        lists = ['ops.json', 'banned-ips.json', 'banned-players.json', 'whitelist.json', 'usercache.json']
        where = root/world
        dimensions = where/'dimensions/minecraft'
        main = where if legacy else dimensions/'overworld'
        dims = [main, dimensions/'the_nether', dimensions/'the_end']
        load = ['forceload add 3 5', 'execute in minecraft:the_nether run forceload add 3 5',
                'execute in minecraft:the_end run forceload add 3 5']
        # У трёх измерений одинаковые координаты и разные блоки. В первый раз
        # каждый fill меняет один блок, после перезапуска все три меняют ноль.
        markers = ['fill 3 100 5 3 100 5 gold_block',
                   'execute in minecraft:the_nether run fill 3 100 5 3 100 5 iron_block',
                   'execute in minecraft:the_end run fill 3 100 5 3 100 5 copper_block']
        scores = ['scoreboard objectives add layout dummy', 'scoreboard players set Marker layout 77']
        verify = ['execute if block 3 100 5 gold_block run say saved-overworld',
                  'execute if score Marker layout matches 77 run say saved-scoreboard', *markers]
        text = self.launch(root, ['whitelist on', *load, *markers, *scores, 'save-all'])
        require(text.count('Заполнено блоков: 1') == 3, text)
        require('white-list=true' in properties.read_text(encoding='utf-8').splitlines(), text)
        require(not (root/('server.properties' if legacy else 'config/server.properties')).exists(), 'два конфига')
        require(all(json.loads((root/p).read_text(encoding='utf-8')) == [] for p in lists), 'списки')
        require(op.read_bytes() == b'[\n]\n', 'список операторов переписан без команды')
        require((where/'level.dat').is_file() and (where/'session.lock').is_file(), 'корень мира')
        manifest = where/'mcsa-world.json'
        raw = manifest.read_bytes()
        require(json.loads(raw).get('directories') == (None if legacy else 'dimensions'), str(raw))
        require((where/('playerdata' if legacy else 'players/data')).is_dir(), 'путь игроков')
        score = where/('data' if legacy else 'data/minecraft')/'scoreboard.dat'
        require(score.is_file() and score.stat().st_size, f'не записано табло {score}')
        for d in dims:
            data = d if legacy else d/'data/minecraft'
            entities = d if legacy else d/'entities'
            for path in [data/'ticks.dat', entities/'dropped-items.mcri', d/'region/r.0.0.mcs']:
                require(path.is_file(), f'нет {path}\n{text}')
        if not legacy:
            require(not (root/'world').exists() and not (where/'region').exists(), 'вторая папка мира')
        first = (root/'logs/latest.log').read_bytes()
        require('Мир сохранён'.encode() in first and b'\x1b' not in first, 'журнал')
        # Своя функция подтверждает выбор корня при нестандартном имени мира.
        commands = where/'datapacks/layout/data/layout/function'
        commands.mkdir(parents=True)
        (commands/'marker.mcfunction').write_text('say saved-function\n', encoding='utf-8')
        # После правки на Windows BOM у первого ключа не должен сбрасывать
        # выбор существующего мира или явное отключение отчётов.
        if not legacy:
            for path, key in [(properties, 'level-name'), (root/'config/mcsa.properties', 'send-error-reports')]:
                lines = path.read_text(encoding='utf-8').splitlines()
                lines.sort(key=lambda line: not line.startswith(key + '='))
                path.write_bytes(('\r\n'.join(lines) + '\r\n').encode('utf-8-sig'))
        text = self.launch(root, ['whitelist off', *load, *verify, 'function layout:marker'])
        require('white-list=false' in properties.read_text(encoding='utf-8').splitlines(), text)
        if not legacy:
            require(not (root/'world').exists(), 'BOM вызвал создание второго мира')
            for path, value in [(properties, 'level-name=' + world), (root/'config/mcsa.properties', 'send-error-reports=false')]:
                raw_settings = path.read_bytes()
                require(raw_settings.startswith((value + '\r\n').encode('utf-8-sig')), f'первый ключ {path}')
                require(b'\n' not in raw_settings.replace(b'\r\n', b''), f'смешанные окончания строк {path}')
        require(text.count('Заполнено блоков: 0') == 3, text)
        for marker in ('saved-overworld', 'saved-function', 'saved-scoreboard'):
            require('[Server] ' + marker in text, text)
        archives = list((root/'logs').glob('????-??-??-*.log.gz'))
        require(len(archives) == 1 and gzip.decompress(archives[0].read_bytes()) == first, 'первый журнал')
        require(raw == manifest.read_bytes(), 'манифест изменился')
        if legacy:
            # Меняем расположение только настроек во временной копии.
            require(not (root/'Arena').exists(), 'старый конфиг сменил имя мира')
            old = properties.read_text(encoding='utf-8')
            require('level-name=Arena' in old.splitlines(), 'изменился старый level-name')
            properties.write_text(old.replace('level-name=Arena', 'level-name=world'), encoding='utf-8')
            properties.rename(root/'server.properties')
            text = self.launch(root, [*load, *verify])
            require('saved-overworld' in text and 'saved-scoreboard' in text
                    and text.count('Заполнено блоков: 0') == 3, text)
            require(not (dimensions/'overworld').exists(), text)
            require(raw == manifest.read_bytes() and (where/'playerdata').exists(), 'перенесён старый мир')
        conflict = where/('players/data' if legacy else 'playerdata')
        conflict.mkdir(parents=True)
        (conflict/'sample.mcrw').write_bytes(b'preserve me')
        self.launch(root, reject='другой раскладки')

    def boundaries(self, base, port):
        root, _ = prepare(base, 'one', port, extra='enable-nether=false\nenable-end=false\n')
        self.launch(root)
        dimensions = root/'world/dimensions/minecraft'
        require({p.name for p in dimensions.iterdir()} == {'overworld'}, 'отключённые измерения')
        root, props = prepare(base, 'both', port + 1)
        (root/'config/server.properties').write_bytes(props.read_bytes())
        props.write_text('level-name=template\nmotd=panel\n', encoding='utf-8')
        before = props.read_bytes()
        text = self.launch(root)
        require('Использую config/server.properties' in text and 'level-name' in text, 'панель без предупреждения')
        require(props.read_bytes() == before and not (root/'template').exists()
                and (root/'world/level.dat').is_file(), 'панель изменила корневой шаблон или подменила мир')
        root, _ = prepare(base, 'unmarked', port + 2)
        (root/'world').mkdir()
        (root/'world/level.dat').write_bytes(b'do not change this')
        text = self.launch(root, reject='исходный профиль мира неизвестен')
        require('--upgrade-world-26.3' not in text, 'нельзя советовать перенос без определения формата')
        if os.name == 'posix':
            import fcntl
            root, _ = prepare(base, 'locked', port + 12, world='Мой мир')
            with (root/'.mcsa-Мой мир.lock').open('xb') as lock:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                text = self.launch(root, reject='уже занята другим процессом')
                require('--upgrade-world-26.3' not in text, 'замок мира ошибочно принят за старый мир')
                require(not (root/'Мой мир').exists(), 'запись в занятый мир')
        else:
            root, _ = prepare(base, 'unsupported-upgrade', port + 12)
            self.launch(root, reject='доступен в сборке для Linux', arguments=['--upgrade-world-26.3', 'world'])
        for i, world in enumerate(('../escape', 'logs', 'Plugins', 'a/b', 'a\\b', 'a:b', '.', '..', '.hidden')):
            root, _ = prepare(base, f'invalid-{i}', port + 3 + i, world=world)
            self.launch(root, reject='level-name')
        require(not (base/'escape').exists(), 'запись вне сервера')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', required=True, type=Path)
    parser.add_argument('--port', type=int, required=True)
    args = parser.parse_args()
    require(26000 <= args.port <= 29980, 'нужен отдельный диапазон портов')
    for port in range(args.port, args.port + 15):
        with socket.socket() as test:
            test.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            test.bind(('127.0.0.1', port))
    probe = Probe(args.binary)
    with tempfile.TemporaryDirectory(prefix='mcsa-layout-') as name:
        base = Path(name)
        probe.restart(base, args.port, False)
        probe.restart(base, args.port + 1, True)
        probe.boundaries(base, args.port + 2)
    print(json.dumps(dict(sha256=digest(probe.binary), launches=len(probe.cases), passed=probe.cases)))


if __name__ == '__main__':
    main()
