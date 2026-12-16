"""Сверка двух записей камеры 26.3 и сохранённых участков этих же миров."""
import argparse
from fractions import Fraction
import hashlib
import json
import math
from pathlib import Path
import re
import subprocess

from worldgen_exact_263 import compare_worlds, parse_plan


CLIENT_SHA1 = 'e877b6a07acd633fb3bb475002175cec036e7b87'
SERVER_SHA256 = 'd052f14d7a173734fba553711e5b570162e2f2a313267ee31a21b975a679be64'
TOLERANCE = .002


def require(value, message):
    if not value:
        raise ValueError(message)


def is_digest(value):
    return isinstance(value, str) and re.fullmatch('[a-f0-9]{64}', value) is not None


def number(value):
    return type(value) in (float, int) and -1e9 <= value <= 1e9 and math.isfinite(value)


def camera_error(expected, actual):
    """x, y, z в блоках, yaw и pitch в градусах. Только yaw циклический."""
    for row in (expected, actual):
        require(isinstance(row, list) and len(row) == 5
                and all(number(v) for v in row)
                and -90 <= row[4] <= 90, 'неверное положение камеры')
    return [abs((a - b + 180) % 360 - 180) if i == 3 else abs(a - b)
            for i, (a, b) in enumerate(zip(expected, actual))]


def check_route(route, row, seed):
    """Проверяем план независимо от совпадения двух журналов между собой."""
    require(str(seed) == route['seed'] and type(route['fps']) is int and type(route['view']) is int
            and (row['view'], row['fps']) == (route['view'], route['fps']), 'другие параметры маршрута')
    offset = 0
    for i, segment in enumerate(route['segments']):
        start, end, size = segment['from'], segment['to'], segment['frames']
        camera_error(start, end)
        require(type(size) is int and 1 <= size <= len(row['samples']) - offset,
                'другой размер участка')
        for j in range(size):
            t = j / max(1, size - 1)
            expected = [round(a + (b - a) * t, 5) for a, b in zip(start, end)]
            sample = row['samples'][offset + j]
            require((sample['segment'], sample['index'], sample['pose']) == (i, j, expected),
                    f'отклонение от маршрута в кадре {offset + j}')
        offset += size
    require(offset == len(row['samples']), 'другая длина маршрута')


def verify_cameras(vanilla, ours, seed, route=None):
    require(vanilla['binary'] == SERVER_SHA256, 'нужен оригинал 26.3')
    require(ours['binary'] != SERVER_SHA256, 'второй сервер тоже оригинал')
    return verify_pair(vanilla, ours, seed, route,
                       (('vanilla', 'vanilla', CLIENT_SHA1), ('mcsa', 'mcsa', CLIENT_SHA1)))


def verify_pair(left_log, right_log, seed, route, specs):
    repeated = {}
    for row, (name, server, client) in zip((left_log, right_log), specs, strict=True):
        require(row['server'] == server and row['status'] == 'complete' and row['errors'] == []
                and all(type(row[k]) is int and row[k] == 0 for k in ('client_exit', 'server_exit')),
                f'{name}: неполная запись')
        require(type(row['seed']) is int and row['seed'] == seed and row['client_sha1'] == client,
                f'{name}: другой клиент или сид')
        require(is_digest(row['binary']) and is_digest(row['clip_sha256']),
                f'{name}: неверный хеш')
        require(type(row['fps']) is int and 1 <= row['fps'] <= 120 and type(row['view']) is int
                and 2 <= row['view'] <= 32, f'{name}: неверная частота или дальность')
        require(isinstance(row['samples'], list) and row['samples']
                and type(row['acks']) is int and row['acks'] >= len(row['samples']),
                f'{name}: нужны подтверждения клиента')
        ids = set()
        repeated[name] = []
        last_time = -1
        segment, index = -1, -1
        for n, frame in enumerate(row['samples']):
            if frame['segment'] != segment:
                segment += 1
                index = -1
            index += 1
            require(all(type(frame[k]) is int for k in ('frame', 'segment', 'index', 'teleport', 'chunks'))
                    and (frame['frame'], frame['segment'], frame['index']) == (n, segment, index)
                    and number(frame['t']) and frame['t'] >= 0 and frame['t'] > last_time
                    and frame['chunks'] > 0 and frame['teleport'] not in ids and is_digest(frame['rgb_sha256']),
                    f'{name}: неверный порядок или повтор в кадре {n}')
            require(max(camera_error(frame['pose'], frame['confirmed'])) <= TOLERANCE,
                    f'{name}: камера не подтверждена в кадре {n}')
            # Подтверждение телепорта не гарантирует, что клиент успел отрисовать кадр.
            if n:
                previous = row['samples'][n-1]
                if frame['pose'] != previous['pose'] and frame['rgb_sha256'] == previous['rgb_sha256']:
                    repeated[name].append(n)
            ids.add(frame['teleport'])
            last_time = frame['t']
    require((left_log['view'], left_log['fps']) == (right_log['view'], right_log['fps']), 'различаются настройки')
    a, b = left_log['samples'], right_log['samples']
    require(len(a) == len(b), 'разная длина маршрута')
    if route is not None:
        check_route(route, left_log, seed)
    maxima = [0.] * 5
    for n, (left, right) in enumerate(zip(a, b)):
        require(all(left[k] == right[k] for k in ('segment', 'index', 'pose')),
                f'разные маршруты в кадре {n}')
        errors = camera_error(left['confirmed'], right['confirmed'])
        require(max(errors) <= TOLERANCE, f'разное положение камеры в кадре {n}')
        maxima = list(map(max, maxima, errors))
    return {'frames': len(a), 'segments': 1 + a[-1]['segment'], 'view': left_log['view'],
            'fps': left_log['fps'], 'max_error_xyz_yaw_pitch': maxima,
            'same_pixels_after_move': repeated, 'checked_route': route is not None}


def digest(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()


def decoded_size(path, frames, fps):
    output = subprocess.run(
        ['ffprobe', '-v', 'error', '-threads', '2', '-protocol_whitelist', 'file', '-f', 'mov',
         '-count_frames', '-show_frames', '-show_entries',
         'stream=codec_type,codec_name,width,height,avg_frame_rate,nb_read_frames,time_base:frame=best_effort_timestamp',
         '-of', 'json', str(path.resolve(strict=True))], check=True, timeout=300, capture_output=True)
    require(not output.stderr, 'ошибка при декодировании')
    info = json.loads(output.stdout)
    stream, = info['streams']
    require(stream['codec_type'] == 'video' and stream['codec_name'] == 'h264'
            and int(stream['nb_read_frames']) == len(info['frames']) == frames
            and Fraction(stream['avg_frame_rate']) == fps, 'видеоряд не совпадает с журналом')
    tick = Fraction(stream['time_base'])
    require(tick > 0 and all(f['best_effort_timestamp'] * tick * fps == i
                             for i, f in enumerate(info['frames'])), 'разрыв временной шкалы видео')
    return [stream['width'], stream['height']]


def check_rgb(path, samples, size):
    """Сверяем порядок и каждый байт RGB с захватом до записи без потерь."""
    result = subprocess.run(
        ['ffmpeg', '-v', 'error', '-nostdin', '-filter_threads', '1', '-threads', '2',
         '-protocol_whitelist', 'file', '-f', 'mov', '-i', str(path.resolve(strict=True)),
         '-map', '0:v:0', '-fps_mode', 'passthrough', '-c:v', 'rawvideo', '-pix_fmt', 'rgb24',
         '-threads', '1', '-f', 'framehash', '-hash', 'sha256', '-'],
        check=True, timeout=300, capture_output=True, text=True)
    require(not result.stderr, 'ошибка при декодировании RGB')
    lines = [line for line in result.stdout.splitlines() if not line.startswith('#')]
    require(len(lines) == len(samples), 'разное число кадров RGB')
    for i, (line, frame) in enumerate(zip(lines, samples)):
        cols = [s.strip() for s in line.split(',')]
        require(len(cols) == 6 and cols[0] == '0' and cols[4] == str(size[0]*size[1]*3)
                and cols[5] == frame['rgb_sha256'], f'изменились пиксели RGB в кадре {i}')


def verify_clip(path, row, require_rgb=False):
    require(digest(path) == row['clip_sha256'], 'изменён файл видео')
    size = decoded_size(path, len(row['samples']), row['fps'])
    if require_rgb:
        check_rgb(path, row['samples'], size)
        require(digest(path) == row['clip_sha256'], 'изменился файл во время проверки RGB')
    return size


def world_files(world):
    paths = [world / 'level.dat', world / 'mcsa-world.json', world / 'data/minecraft/world_gen_settings.dat']
    for region in ('region', 'dimensions/minecraft/overworld/region'):
        paths.extend(p for p in (world / region).glob('r.*.*.*')
                     if re.fullmatch(r'r\.-?\d+\.-?\d+\.mc[sa]', p.name))
    return [p for p in sorted(paths) if p.is_file()]


def separate_worlds(*saves):
    """Символические и жёсткие ссылки между запусками не дают независимых копий."""
    seen = set()
    for world in saves:
        files = set()
        for path in [world, *world_files(world)]:
            stat = path.stat()
            files.add((stat.st_dev, stat.st_ino))
        require(files.isdisjoint(seen), 'для каждого запуска нужна отдельная копия мира')
        seen.update(files)


def world_hashes(world):
    """Хеши файлов после остановки сервера. Не включаем игроков, журналы и настройки сервера."""
    result = {p.relative_to(world).as_posix(): digest(p) for p in world_files(world)}
    require('level.dat' in result and any(k.endswith(('.mca', '.mcs')) for k in result),
            'неполное сохранение мира')
    return result


def verify_inputs(rows, roots, coords, binary=None, require_worlds=False):
    """Старые записи без хешей мира отмечаем явно. Не заменяем их аттестацией задним числом."""
    bound = ['world_sha256' in row for row in rows]
    require(len(rows) == len(roots) == 2 and bound[0] == bound[1]
            and (bound[0] or not require_worlds), 'нужны хеши обоих миров из журналов записи')
    if bound[0]:
        separate_worlds(*(root / 'world' for root in roots))
        for row, root in zip(rows, roots):
            require(world_hashes(root / 'world') == row['world_sha256'],
                    'сохранение мира не совпадает с журналом записи')
    if binary is not None:
        require(digest(binary) == rows[1]['binary'], 'указанная сборка не совпадает с записью')
    coverage = {}
    for row in rows:
        coverage[row['server']] = sum((math.floor(f['confirmed'][0]/16), math.floor(f['confirmed'][2]/16))
                                      in coords for f in row['samples'])
    return dict(worlds_bound=bound[0], candidate_checked=binary is not None, frames_in_area=coverage)


def verify(ours, vanilla, plan, route=None, binary=None, require_worlds=False, require_rgb=False):
    seed, dimension, coords = parse_plan(plan)
    require(dimension == 'overworld', 'нужен маршрут в обычном мире')
    raw = [(root / 'out/report.json').read_bytes() for root in (vanilla, ours)]
    rows = list(map(json.loads, raw))
    camera = verify_cameras(*rows, seed, route)
    sizes = [verify_clip(root / 'out/poses.mp4', row, require_rgb) for root, row in zip((vanilla, ours), rows)]
    require(sizes[0] == sizes[1], 'разное разрешение')
    terrain = compare_worlds(ours / 'world', vanilla / 'world', plan)
    require(terrain['recording_valid'], f"неполные данные мира {terrain['errors']}")
    evidence = verify_inputs(rows, (vanilla, ours), coords, binary, require_worlds)
    evidence['rgb_verified'] = require_rgb
    return {'seed': seed, 'camera': camera, 'size': sizes[0], 'evidence': evidence,
            'recordings': {r['server']: dict(binary=r['binary'], client_sha1=r['client_sha1'],
                                             clip_sha256=r['clip_sha256'],
                                             log_sha256=hashlib.sha256(blob).hexdigest())
                           for r, blob in zip(rows, raw)},
            'terrain': terrain, 'route': route}


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for field in ('vanilla', 'ours', 'plan', 'output'):
        parser.add_argument('--' + field, type=Path, required=True)
    parser.add_argument('--route', type=Path, help='Исходные отрезки полёта, сид строкой')
    parser.add_argument('--ours-binary', type=Path, help='Сверить файл сборки ядра с хешем в журнале')
    parser.add_argument('--require-world-hashes', action='store_true', help='Требовать хеши файлов обоих миров при записи')
    parser.add_argument('--require-rgb-hashes', action='store_true', help='Сверить каждый декодированный кадр с захватом RGB')
    args = parser.parse_args()
    report = verify(args.ours, args.vanilla, json.loads(args.plan.read_text()),
                    json.loads(args.route.read_text()) if args.route else None,
                    args.ours_binary, args.require_world_hashes, args.require_rgb_hashes)
    with args.output.open('x') as out:
        json.dump(report, out, ensure_ascii=False, indent=2)
    print(json.dumps({'camera': report['camera'], 'totals': report['terrain']['totals']}, ensure_ascii=False))
