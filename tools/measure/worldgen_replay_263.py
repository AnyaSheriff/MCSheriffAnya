"""Один сохранённый мир MCSA, два полёта на клиентах 26.3 и 1.21.11."""
import argparse
from copy import copy
import json
from pathlib import Path

import numpy as np

from genaudit_263_io import Reader, level, region_dir
from worldgen_exact_263 import chunk_data, parse_plan, saved_seed
from worldgen_flight_263 import (CLIENT_SHA1, SERVER_SHA256, digest, require, separate_worlds, verify_clip,
                                 verify_pair, world_hashes)
from worldgen_flight_map_263 import create_data, heights, render_html, verify_composite
from worldgen_stage_263 import natural

# Та же закреплённая пара клиентов, что и в tools/protocol-bridge/live_client.py.
CLIENT_774 = 'ba2df812c2d12e0219c489c4cd9a5e1f0760f5bd'
LABELS = ('777', '774')


def verify_clients(native, legacy, seed, route, starting_world, candidate):
    require(candidate != SERVER_SHA256 and native['binary'] == legacy['binary'] == candidate,
            'нужен один файл ядра для обоих клиентов')
    require(all(type(row['protocol']) is int and row['protocol'] == protocol
                for row, protocol in ((native, 777), (legacy, 774))), 'другие клиентские протоколы')
    require(starting_world and native['starting_world'] == legacy['starting_world'] == starting_world,
            'разные начальные сохранения')
    camera = verify_pair(native, legacy, seed, route,
                         (('777', 'mcsa', CLIENT_SHA1), ('774', 'mcsa', CLIENT_774)))
    if route.get('freeze', False):
        for row in (native, legacy):
            require(row.get('ticking') and all(state == [20, 1] for state in row['ticking']),
                    'нет подтверждения заморозки мира в сетевом журнале')
        camera['frozen'] = True
    return camera


def read_mcs_states(reader, path, wanted=None):
    """Декодируем MCS один раз, сохраняя различия состояний одного блока."""
    require(path.suffix == '.mcs', 'номера состояний доступны только в сохранениях MCS')
    # В отдельной копии таблица перевода возвращает номер состояния. Неизвестные
    # номера по-прежнему дают 65535 и отклоняются штатным декодером. Для подсчёта
    # горизонтальных брёвен ему нужны имена, индексированные теми же номерами.
    raw = copy(reader)
    known = reader.states != 65535
    raw.states = np.arange(len(known), dtype=reader.states.dtype)
    raw.states[~known] = 65535
    raw.names = np.empty(len(known), dtype=object)
    raw.names[known] = np.asarray(reader.names, dtype=object)[reader.states[known]]
    for x, z, states, biomes, _ in raw.read(path, wanted):
        yield x, z, reader.states[states], biomes, states


def read_chunks(reader, world, seed, wanted):
    saved_seed(world, level(world), seed)
    profile = json.loads((world / 'mcsa-world.json').read_text())
    require(profile['schema'] == 1 and profile['gameplay_version'] == '26.3', 'нужен мир ядра 26.3')
    saved = {}
    for rx, rz in sorted({(x//32, z//32) for x, z in wanted}):
        f = region_dir(world, 'overworld') / f'r.{rx}.{rz}.mcs'
        for x, z, blocks, biomes, states in read_mcs_states(reader, f, wanted):
            require((x, z) in wanted and (x, z) not in saved, 'посторонний или повторный чанк')
            _, cells, top = chunk_data(reader, blocks, biomes)
            saved[x, z] = blocks, cells, top, states
    require(saved.keys() == wanted, 'не хватает чанков')
    return saved


def differences(names, a, b):
    """Общий Reader для имён, один формат MCS и одна сборка для номеров состояний."""
    require(a and a.keys() == b.keys(), 'разное покрытие')
    ground = np.array([natural(name) for name in names])
    examples = []
    changes = {key: 0 for key in ('block_names', 'block_states', 'same_name_state_changes',
                                  'biome_cells', 'ground_heights', 'top_heights')}
    for cx, cz in sorted(a):
        left, bio, top, states = a[cx, cz]
        right, other, roof, next_states = b[cx, cz]
        require(states.shape == left.shape == right.shape == next_states.shape == (384, 16, 16),
                'неполный массив состояний')
        renamed = left != right
        mask = states != next_states
        require(not np.any(renamed & ~mask), 'одинаковые номера состояний дали разные блоки')
        changes['block_names'] += int(renamed.sum())
        changes['block_states'] += int(mask.sum())
        changes['same_name_state_changes'] += int(np.count_nonzero(mask & ~renamed))
        changes['biome_cells'] += int(np.count_nonzero(bio != other))
        changes['top_heights'] += int(np.count_nonzero(top != roof))
        changes['ground_heights'] += int(np.count_nonzero(heights(ground[left]) != heights(ground[right])))
        if len(examples) < 12:
            for y, z, x in np.argwhere(mask)[:12-len(examples)]:
                examples.append(dict(x=int(cx*16+x), y=int(y-64), z=int(cz*16+z),
                                     before=names[left[y,z,x]], after=names[right[y,z,x]],
                                     before_state=int(states[y,z,x]), after_state=int(next_states[y,z,x])))
    return dict(changes=changes, examples=examples)


def verify(native, legacy, source, binary, plan, route, video=None, top=0, require_worlds=False,
           require_rgb=False):
    seed, dimension, coords = parse_plan(plan)
    require(dimension == 'overworld', 'нужен маршрут в обычном мире')
    require(len(coords) <= 256, 'слишком большой участок')
    separate_worlds(source, native/'world', legacy/'world')
    initial = world_hashes(source)
    roots = native, legacy
    rows = [json.loads((root / 'out/report.json').read_text()) for root in roots]
    camera = verify_clients(*rows, seed, route, initial, digest(binary))
    clips = [root / 'out/poses.mp4' for root in roots]
    sizes = [verify_clip(path, row, require_rgb) for path, row in zip(clips, rows)]
    require(sizes[0] == sizes[1], 'разное разрешение')
    recording = {key: {k: row[k] for k in ('binary', 'client_sha1', 'clip_sha256')}
                 for key, row in zip(LABELS, rows)}
    hashes = [world_hashes(root / 'world') for root in roots]
    bound = ['world_sha256' in row for row in rows]
    require(bound[0] == bound[1] and (bound[0] or not require_worlds), 'нужны хеши обоих конечных миров')
    if bound[0]:
        require(hashes == [row['world_sha256'] for row in rows], 'конечные сохранения не совпадают с записью')
    reader = Reader()
    worlds = [read_chunks(reader, folder, seed, coords) for folder in (source, native/'world', legacy/'world')]
    require(initial == world_hashes(source) and hashes == [world_hashes(root / 'world') for root in roots],
            'изменились входы за время сравнения')
    result = dict(seed=seed, starting_world=initial, final_worlds_bound=bound[0], camera=camera,
                  recordings=recording, rgb_verified=require_rgb, size=sizes[0], chunks=len(coords),
                  block_names=len(coords)*98304,
                  block_states=len(coords)*98304, biome_cells=len(coords)*1536, columns=len(coords)*256,
                  source_to_777=differences(reader.names, worlds[0], worlds[1]),
                  source_to_774=differences(reader.names, worlds[0], worlds[2]),
                  native_to_legacy=differences(reader.names, worlds[1], worlds[2]))
    if video:
        result['video'] = verify_composite(video, result, clips, top, LABELS)
    return result


def check_same_flight(worlds, route, plan, replay):
    """Можно менять паузы на прорисовку, но не позы, игру, сборку или область."""
    seed, _, coords = parse_plan(plan)
    require(worlds['seed'] == seed == replay['seed'] and worlds['size'] == replay['size'],
            'сиды или размеры записей не совпадают')
    require(sorted(tuple(row['chunk']) for row in worlds['terrain']['chunks']) == sorted(coords),
            'сравниваются разные участки карты')
    require(worlds['recordings']['mcsa']['binary'] == replay['recordings']['777']['binary'],
            'мир снят на другой сборке')
    require(worlds.get('route') and all(worlds['route'][k] == route[k] for k in ('view', 'fps', 'segments')),
            'разные маршруты двух пар')
    require(replay['camera'].get('frozen') and replay['final_worlds_bound'] and replay['rgb_verified']
            and worlds['evidence']['worlds_bound'] and worlds['evidence']['rgb_verified'],
            'для совмещения нужны проверенные кадры и сохранения, при повторе остановите тики')


def combined_page(args, plan, route, replay):
    """Проверяем обе пары заново, используя один и тот же каталог мира MCSA."""
    report_file, vanilla, video = args.worlds
    require(args.source.name == 'world' and args.source.is_dir(), 'нужен каталог world из первого полёта')
    require(args.html.resolve().parent == video.resolve().parent == args.video.resolve().parent
            and not video.samefile(args.video), 'положите два разных ролика рядом с HTML')
    worlds = json.loads(report_file.read_text())
    check_same_flight(worlds, route, plan, replay)
    ours = args.source.parent
    data = create_data(worlds, vanilla, ours, args.ours_binary)
    require(world_hashes(args.source) == replay['starting_world'], 'после повторов исходный мир изменился')
    original = verify_composite(video, worlds, [r / 'out/poses.mp4' for r in (vanilla, ours)], args.video_top)
    data['clients'] = dict(video=replay['video'], states=replay['block_states'],
                           changes={key: replay[key]['changes'] for key in
                                    ('source_to_777', 'source_to_774', 'native_to_legacy')})
    return render_html(data, args.focus, original, args.titles)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('native', 'legacy', 'source', 'ours-binary', 'plan', 'route', 'output'):
        parser.add_argument('--' + name, type=Path, required=True)
    parser.add_argument('--video', type=Path)
    parser.add_argument('--video-top', type=int, default=0)
    parser.add_argument('--require-world-hashes', action='store_true')
    parser.add_argument('--require-rgb-hashes', action='store_true', help='Сверить каждый декодированный кадр с захватом RGB')
    parser.add_argument('--worlds', nargs=3, type=Path, metavar=('REPORT', 'VANILLA', 'MP4'),
                        help='Отчёт, каталог Vanilla и видео сравнения генерации для общей страницы')
    parser.add_argument('--html', type=Path)
    parser.add_argument('--titles', nargs='+')
    parser.add_argument('--focus', type=int, nargs=2, metavar=('X', 'Z'))
    args = parser.parse_args()
    if bool(args.worlds) != bool(args.html) or (args.html and not args.video):
        parser.error('для общей страницы укажите --worlds, --video и --html')
    plan, route = json.loads(args.plan.read_text()), json.loads(args.route.read_text())
    report = verify(args.native, args.legacy, args.source, args.ours_binary,
                    plan, route,
                    args.video, args.video_top, args.require_world_hashes, args.require_rgb_hashes)
    if args.html:
        page = combined_page(args, plan, route, report)
        with args.html.open('x') as out:
            out.write(page)
    with args.output.open('x') as out:
        json.dump(report, out, ensure_ascii=False, indent=2)
    print(json.dumps(report['native_to_legacy'], ensure_ascii=False))
