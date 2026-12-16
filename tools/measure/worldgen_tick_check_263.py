"""Сверка девяти чанков MCSA 26.3 до первого такта и после шагов в том же мире."""
import argparse
import gzip
import hashlib
import json
from pathlib import Path

import numpy as np

from genaudit_263_io import Reader
from worldgen_flight_263 import digest, require, separate_worlds, world_hashes
from worldgen_replay_263 import differences, read_chunks
from worldgen_stage_263 import EARLY_STAGES, STAGES, decode_stage


def read_final(path):
    """Только конечная стадия отдельной трассы полёта. Основной набор сидов не меняем."""
    seed = None
    chunks = {}
    with gzip.open(path, 'rt') as stream:
        for line in stream:
            row = json.loads(line)
            if seed is None:
                seed = row['seed']
            chunk = tuple(row['chunk'])
            require(row['schema'] == 3 and row['version'] == '26.3' and row['density_router'] is False
                    and type(row['seed']) is int and seed == row['seed']
                    and len(chunk) == 2 and all(type(v) is int for v in chunk)
                    and chunk not in chunks and len(chunks) < 9, 'неверный чанк трассы')
            require(tuple(s['stage'] for s in row['stages']) == EARLY_STAGES + STAGES,
                    'пропущен или переставлен этап генерации')
            final = row['stages'][-1]
            identity = row['identity']
            require(identity['equal_blockstates'] is True and identity['equal_biomes'] is True
                    and identity['compared_blockstates'] == 98304 and identity['compared_biomes'] == 1536
                    and identity['ordinary_blockstates_sha256'] == final['blockstates_sha256']
                    and identity['ordinary_biome_ids_sha256'] == final['biome_ids_sha256'],
                    'обычный генератор и трасса расходятся')
            chunks[chunk] = (*decode_stage(final), final['blockstates_sha256'])
    require(len(chunks) == 9, 'требуется девять чанков')
    left, top = min(chunks)
    require(set(chunks) == {(left + x, top + z) for x in range(3) for z in range(3)},
            'требуется квадрат 3 × 3')
    return seed, chunks


def check_initial(names, chunks, frozen):
    require(frozen.keys() == chunks.keys(), 'не совпадают наборы чанков')
    for key, (blocks, cells, expected) in chunks.items():
        codes, biomes, _, states = frozen[key]
        checksum = hashlib.sha256(b'mcsa-stage-blockstates-v1:y,z,x:i32be\n'
                                  + states.astype('>i4').tobytes()).hexdigest()
        require(checksum == expected and np.array_equal(np.asarray(names, dtype=object)[codes], blocks)
                and np.array_equal(biomes, cells), f'первое сохранение уже отличается в чанке {key}')


def world_age(world):
    # Возраст мира увеличивается с каждым тактом. Команда time set меняет смещение часов.
    values = {}
    for line in (world / 'level.dat').read_text().splitlines():
        key, sep, value = line.partition('=')
        if sep and key.strip() in ('age', 'type'):
            require(key.strip() not in values, 'повтор поля в level.dat')
            values[key.strip()] = value.strip()
    require(values.get('type') == 'minecraft:normal' and values.get('age', '').isdecimal(),
            'нужен возраст обычного мира ядра')
    return int(values['age'])


def compare_series(trace, worlds):
    """Каждый результат считается от первой копии, включая изменения при том же имени."""
    require(len(worlds) >= 2, 'нужны начальная и последующая копии')
    separate_worlds(*worlds)
    trace_hash = digest(trace)
    seed, chunks = read_final(trace)
    reader = Reader()
    rows = []
    for world in worlds:
        files = world_hashes(world)
        age = world_age(world)
        current = read_chunks(reader, world, seed, set(chunks))
        require(files == world_hashes(world), 'во время проверки изменилось сохранение')
        if not rows:
            check_initial(reader.names, chunks, current)
            initial = current
            row = {}
        else:
            require(age > rows[-1]['age'], 'возраст мира должен увеличиваться')
            row = differences(reader.names, initial, current)
        rows.append(dict(age=age, ticks=age - rows[0]['age'] if rows else 0, world_sha256=files, **row))
    require(digest(trace) == trace_hash, 'во время проверки изменилась трасса')
    return dict(seed=str(seed), chunks=sorted(chunks), trace_sha256=trace_hash, snapshots=rows)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--trace', type=Path, required=True)
    parser.add_argument('worlds', type=Path, nargs='+', help='копии мира в порядке сохранения')
    args = parser.parse_args()
    print(json.dumps(compare_series(args.trace, args.worlds), indent=2, ensure_ascii=False))
