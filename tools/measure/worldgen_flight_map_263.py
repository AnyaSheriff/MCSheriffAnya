"""Подготавливает высоты и разрезы из сохранений, проверенных worldgen_flight_263."""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import re
import subprocess

import numpy as np

from genaudit_263_io import Reader, region_dir
from worldgen_exact_263 import array_hash, chunk_data
from worldgen_flight_263 import decoded_size, digest, require, verify_cameras, verify_clip, verify_inputs
from worldgen_stage_263 import AIR, natural


def material(name):
    """Условные цвета для разреза. Для расчёта грунта используем отдельный список natural()."""
    if name in AIR:
        return 0
    if name in ('water', 'bubble_column'):
        return 1
    if name == 'lava':
        return 2
    if name in ('grass_block', 'mycelium', 'podzol', 'moss_block'):
        return 3
    if name.endswith('dirt') or name in ('mud', 'clay'):
        return 4
    if name in ('sand', 'red_sand', 'gravel', 'sandstone', 'red_sandstone'):
        return 5
    if name.endswith('_ore') or (name.startswith('raw_') and name.endswith('_block')):
        return 6
    if name in ('deepslate', 'bedrock'):
        return 7
    if name.endswith(('_leaves', '_log', '_wood', '_grass')) or name in ('vine', 'fern'):
        return 8
    if name in ('ice', 'snow', 'snow_block', 'packed_ice', 'blue_ice', 'powder_snow'):
        return 9
    return 10 if natural(name) else 11


def encode_section(classes):
    """Столбцы идут по Z, затем X, по Y снизу вверх. В младших 9 битах длина отрезка."""
    require(classes.ndim == 3 and classes.shape[0] == 384 and classes.dtype == np.uint8
            and classes.size > 0 and classes.max() < 128, 'неверный массив разреза')
    stream = classes.transpose(1, 2, 0).ravel()
    starts = np.empty(stream.size, dtype=bool)
    starts[1:] = stream[1:] != stream[:-1]
    starts[::384] = True
    offsets = np.flatnonzero(starts)
    lengths = np.diff(offsets, append=stream.size)
    words = (stream[offsets].astype(np.uint16) << 9) | lengths
    return base64.b64encode(words.astype('<u2').tobytes()).decode('ascii')


def heights(mask):
    return np.where(mask.any(axis=0), 319 - np.argmax(mask[::-1], axis=0), -65)


def sky_connected(air):
    """Связность по граням внутри измеренной области. Боковые стенки не считаем выходами."""
    from scipy.ndimage import generate_binary_structure, label

    require(air.ndim == 3 and air.size and air.dtype == np.bool_, 'нужна маска воздуха по Y, Z, X')
    labels, count = label(air, structure=generate_binary_structure(3, 1))
    reaches_top = np.zeros(count+1, dtype=bool)
    reaches_top[labels[-1]] = True
    reaches_top[0] = False  # фон, в том числе вода
    return reaches_top[labels]


def bounds(coords):
    require(0 < len(coords) <= 256, 'для карты нужно от 1 до 256 чанков')
    x, z = zip(*coords)
    width, depth = max(x) - min(x) + 1, max(z) - min(z) + 1
    require(width * depth == len(set(coords)) == len(coords), 'карта должна быть сплошным прямоугольником')
    return min(x)*16, min(z)*16, width*16, depth*16


def read_map(reader, world, label, rows, seed):
    x0, z0, width, depth = bounds(rows)
    data = np.empty((384, depth, width), np.uint16)
    regions = {(x//32, z//32) for x, z in rows}
    decoded = {}
    suffix = '.mcs' if label == 'ours' else '.mca'
    for rx, rz in sorted(regions):
        path = region_dir(world, 'overworld') / f'r.{rx}.{rz}{suffix}'
        for cx, cz, blocks, biomes, _ in reader.read(path, set(rows)):
            coord = (cx, cz)
            require(coord in rows and coord not in decoded, 'посторонний или повторный чанк')
            names, cells, top = chunk_data(reader, blocks, biomes)
            header = dict(version='26.3', seed=seed, dimension='overworld', chunk=[cx, cz])
            expected = rows[coord][label]
            require(array_hash(names, dict(header, kind='block_names', axis='y,z,x')) == expected['block_names_sha256']
                    and array_hash(cells, dict(header, kind='quart_biomes', axis='section,qy,qz,qx')) == expected['biomes_sha256']
                    and top.tolist() == expected['top_non_air_y'], f'изменился чанк {coord}')
            x, z = cx*16-x0, cz*16-z0
            data[:, z:z+16, x:x+16] = blocks
            decoded[coord] = data[:, z:z+16, x:x+16], cells, top
    require(decoded.keys() == rows.keys(), 'неполное покрытие карты')
    ground = np.array([natural(name) for name in reader.names], dtype=bool)
    visible = np.array([name not in AIR for name in reader.names], dtype=bool)
    kinds = np.array([material(name) for name in reader.names], dtype=np.uint8)
    section = kinds[data]
    reachable = sky_connected(section == 0)
    section[reachable] = 12
    return dict(top=heights(visible[data]).ravel().tolist(), ground=heights(ground[data]).ravel().tolist(),
                sky_counts=reachable.sum(axis=(1, 2)).tolist(), section=encode_section(section)), decoded


def verify_totals(rows, vanilla, ours, claimed):
    """Сверяем обе сохранённые палитры в общей нумерации Reader, до группировки по цветам."""
    totals = {}
    for i, (name, field) in enumerate((
            ('block_names', 'block_name_mismatches'), ('biome_cells', 'biome_cell_mismatches'),
            ('top_non_air_heights', 'height_column_mismatches'))):
        mismatches = compared = 0
        for coord, row in rows.items():
            v, m = vanilla[coord][i], ours[coord][i]
            require(v.shape == m.shape, f'разная форма {name} в чанке {coord}')
            count = int(np.count_nonzero(v != m))
            require(count == row[field], f'не совпадает {name} в чанке {coord}')
            mismatches += count
            compared += v.size
        totals[name] = dict(compared=compared, mismatches=mismatches, exact_cells=compared-mismatches)
    require(totals == claimed, 'итоги сравнения не соответствуют данным сохранений')
    return totals


def summarize(vanilla, ours):
    delta = np.asarray(ours) - np.asarray(vanilla)
    absolute = np.abs(delta)
    return dict(mean=float(absolute.mean()), equal=int((delta == 0).sum()),
                maximum=int(absolute.max()), peak=int(absolute.argmax()), count=delta.size,
                near=int((absolute <= 2).sum()), large=int((absolute >= 10).sum()))


def create_data(report, vanilla, ours, binary=None):
    terrain = report['terrain']
    require(terrain['recording_valid'] and report['seed'] == terrain['seed']
            and terrain['dimension'] == 'overworld', 'нужен проверенный участок обычного мира')
    chunks = terrain['chunks']
    raw = [(root / 'out/report.json').read_bytes() for root in (vanilla, ours)]
    logs = list(map(json.loads, raw))
    camera = verify_cameras(*logs, report['seed'], report.get('route'))
    require(all(report['camera'][k] == v for k, v in camera.items() if k != 'checked_route'),
            'журналы не совпадают с проверкой камер')
    rgb_verified = report.get('evidence', {}).get('rgb_verified', False)
    require(type(rgb_verified) is bool, 'неверный признак сверки RGB')
    for row, root, blob in zip(logs, (vanilla, ours), raw):
        source = report['recordings'][row['server']]
        require(hashlib.sha256(blob).hexdigest() == source['log_sha256']
                and all(row[k] == source[k] for k in ('binary', 'client_sha1', 'clip_sha256')),
                'другие исходники записи')
        clip = root / 'out/poses.mp4'
        if rgb_verified:
            require(verify_clip(clip, row, True) == report['size'], 'другой размер кадра')
        else:
            require(digest(clip) == source['clip_sha256'], 'изменился исходный ролик')
    x0, z0, width, depth = bounds([tuple(row['chunk']) for row in chunks])
    rows = {tuple(row['chunk']): row for row in chunks}
    evidence = verify_inputs(logs, (vanilla, ours), rows, binary)
    evidence['rgb_verified'] = rgb_verified
    if 'evidence' in report:
        require(all(report['evidence'][k] == evidence[k] for k in ('frames_in_area', 'worlds_bound')),
                'данные о происхождении записи изменились')
    reader = Reader()
    v, v_chunks = read_map(reader, vanilla / 'world', 'vanilla', rows, report['seed'])
    m, m_chunks = read_map(reader, ours / 'world', 'ours', rows, report['seed'])
    totals = verify_totals(rows, v_chunks, m_chunks, terrain['totals'])
    stats = {key: summarize(v[key], m[key]) for key in ('top', 'ground')}
    require(stats['top']['equal'] == terrain['totals']['top_non_air_heights']['exact_cells']
            and stats['top']['maximum'] == terrain['top_non_air_abs_error_max']
            and round(stats['top']['mean'] * width * depth) == terrain['top_non_air_abs_error_sum'],
            'карта не соответствует проверенным высотам')
    # В браузере не округляем длинный числовой сид.
    return dict(seed=str(report['seed']), x0=x0, z0=z0, width=width, depth=depth,
                vanilla=v, ours=m, stats=stats, totals=totals, camera=camera, evidence=evidence,
                candidate=logs[1]['binary'],
                path=[[*f['confirmed'][:4], f['segment']] for f in logs[0]['samples']])


def check_similarity(lines, frames):
    rows = [re.fullmatch(r'n:(\d+) .* All:([0-9.]+) .*', line) for line in lines.splitlines()]
    require(len(rows) == frames and all(m and int(m[1]) == i for i, m in enumerate(rows, 1)),
            'неполное покадровое сравнение')
    low = min(float(m[2]) for m in rows)
    require(low >= .95, 'итоговое видео отличается от исходных кадров')
    return low


def verify_composite(path, report, sources, y, labels=('vanilla', 'mcsa')):
    """Два исходных вида без масштабирования. Убираем по 2 пикселя по краям разделителя."""
    w, h = report['size']
    frames, fps = (report['camera'][k] for k in ('frames', 'fps'))
    initial = digest(path)
    width, height = decoded_size(path, frames, fps)
    require(width == 2*w and w > 8 and 0 <= y <= height-h and y % 2 == 0, 'неверный размер или отступ')
    scores = []
    for index, src in enumerate(sources):
        require(digest(src) == report['recordings'][labels[index]]['clip_sha256'],
                'другой исходный ролик')
        inputs = ['-threads', '2', '-protocol_whitelist', 'file', '-f', 'mov', '-i']
        compare = (f'[0:v]crop={w-4}:{h}:2:0[a];[1:v]crop={w-4}:{h}:{w*index+2}:{y}[b];'
                   '[a][b]ssim=stats_file=-[out]')
        result = subprocess.run(
            ['ffmpeg', '-v', 'error', '-nostdin', '-filter_complex_threads', '1',
             *inputs, str(src.resolve(strict=True)), *inputs, str(path.resolve(strict=True)),
             '-filter_complex', compare, '-map', '[out]', '-an', '-threads', '1', '-f', 'null', '-'],
            check=True, capture_output=True, timeout=300, text=True)
        require(not result.stderr, 'ошибка при сверке итогового ролика')
        scores.append(check_similarity(result.stdout, frames))
    require(len(scores) == 2 and digest(path) == initial, 'изменилось итоговое видео')
    return dict(name=path.name, sha256=initial, min_ssim=scores, top=y, view_width=w, view_height=h)


def render_html(bundle, focus, video, titles):
    if focus:
        x, z = focus
        require(0 <= x-bundle['x0'] < bundle['width'] and 0 <= z-bundle['z0'] < bundle['depth'],
                'точка за пределами карты')
    require(not video or re.fullmatch(r'[A-Za-z0-9_-]+\.mp4', video['name']), 'нужно локальное имя MP4')
    if bundle.get('clients'):
        other = bundle['clients']['video']
        require(video and re.fullmatch(r'[A-Za-z0-9_-]+\.mp4', other['name'])
                and video['name'] != other['name'], 'нужно другое локальное имя MP4 для клиентов')
    require(not titles or len(titles) == bundle['camera']['segments'], 'нужно название для каждого отрезка')
    template = Path(__file__).with_name('worldgen_flight_263.html').read_text()
    data = json.dumps(dict(bundle, focus=focus, video=video, titles=titles),
                      ensure_ascii=False, separators=(',', ':'), allow_nan=False)
    return template.replace('__FLIGHT_DATA__', data.replace('<', r'\u003c'))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for field in ('report', 'vanilla', 'ours', 'output'):
        parser.add_argument('--' + field, type=Path, required=True)
    parser.add_argument('--html', type=Path)
    parser.add_argument('--ours-binary', type=Path, help='Сверить файл сборки ядра с хешем в журнале')
    parser.add_argument('--video', type=Path, help='Синхронный MP4 рядом с HTML')
    parser.add_argument('--video-top', type=int, default=0, help='Высота полосы над видеорядом, пикс.')
    parser.add_argument('--titles', nargs='+')
    parser.add_argument('--focus', type=int, nargs=2, metavar=('X', 'Z'))
    args = parser.parse_args()
    report = json.loads(args.report.read_text())
    video = None
    if args.video:
        require(args.html and args.video.resolve().parent == args.html.resolve().parent,
                'итоговое видео должно лежать рядом с HTML')
        video = verify_composite(args.video, report, [root / 'out/poses.mp4' for root in (args.vanilla, args.ours)],
                                 args.video_top)
    bundle = create_data(report, args.vanilla, args.ours, args.ours_binary)
    if args.html:
        page = render_html(bundle, args.focus, video, args.titles)
        with args.html.open('x') as out:
            out.write(page)
    with args.output.open('x') as out:
        json.dump(bundle, out, ensure_ascii=False, separators=(',', ':'), allow_nan=False)
    print(json.dumps(bundle['stats'], ensure_ascii=False))
