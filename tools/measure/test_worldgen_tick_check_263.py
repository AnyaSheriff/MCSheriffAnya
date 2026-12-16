import gzip
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import numpy as np

from test_worldgen_stage_263 import snapshot
import worldgen_tick_check_263 as tick


class Steps(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.path = self.root / 'trace.gz'
        final = snapshot()
        self.coords = [(x, z) for x in range(-2, 1) for z in range(-1, 2)]
        self.rows = [dict(seed=1794642758868659387, chunk=key, schema=3, version='26.3',
                          density_router=False, identity=dict(
                              equal_blockstates=True, equal_biomes=True,
                              compared_blockstates=98304, compared_biomes=1536,
                              ordinary_blockstates_sha256=final['blockstates_sha256'],
                              ordinary_biome_ids_sha256=final['biome_ids_sha256']),
                          stages=[dict(stage=s) for s in (tick.EARLY_STAGES + tick.STAGES)[:-1]] + [final])
                     for key in self.coords]

    def write(self, records):
        with gzip.open(self.path, 'wt') as out:
            for row in records:
                out.write(json.dumps(row) + '\n')

    def world(self, age):
        directory = self.root / str(age)
        (directory / 'region').mkdir(parents=True)
        (directory / 'region/r.0.0.mcs').write_bytes(b'test')
        (directory / 'level.dat').write_text(f'age = {age}\ntime-offset = {6000-age}\ntype = minecraft:normal\n')
        return directory

    def chunks(self, state):
        empty = np.zeros((384, 16, 16), dtype=np.uint16)
        biomes = np.full((24, 4, 4, 4), 'plains', dtype=object)
        data = {coord: (empty, biomes, np.full((16, 16), -65), empty.copy()) for coord in self.coords}
        data[-1, -1][3][11, 0, 0] = state
        return data

    def test_age_is_not_daylight_and_changes_are_relative_to_first(self):
        self.write(self.rows)
        worlds = [self.world(n) for n in (1, 96, 101)]
        with patch.object(tick, 'read_chunks', side_effect=[self.chunks(i) for i in [0, 1, 1]]), \
                patch.object(tick, 'Reader') as reader:
            reader.return_value.names = ['air']
            report = tick.compare_series(self.path, worlds)
        self.assertEqual(report['seed'], '1794642758868659387')
        self.assertEqual([r['ticks'] for r in report['snapshots']], [0, 95, 100])
        for row in report['snapshots'][1:]:
            self.assertEqual(row['changes']['same_name_state_changes'], 1)
            self.assertEqual(row['changes']['block_names'], 0)
            self.assertEqual(row['examples'][0]['x'], -16)
            self.assertEqual(row['examples'][0]['z'], -16)
            self.assertEqual(row['examples'][0]['y'], -53)

    def test_frozen_cannot_differ_even_with_matching_names(self):
        self.write(self.rows)
        _, expected = tick.read_final(self.path)
        for actual in [self.chunks(1), self.chunks(0)]:
            if not actual[-1, -1][3].any():
                actual[-1, -1][1][0, 0, 0, 0] = 'river'
            with self.assertRaisesRegex(ValueError, 'первое сохранение'):
                tick.check_initial(['air'], expected, actual)

    def test_duplicate_or_scattered_chunks(self):
        for coord in [self.coords[0], (2, 5)]:
            self.write([dict(self.rows[1], chunk=coord), *self.rows[:1], *self.rows[2:]])
            with self.assertRaises(ValueError):
                tick.read_final(self.path)

    def test_trace_identity_is_mandatory(self):
        first = self.rows[0]
        for edit in [dict(schema=2), dict(density_router=True),
                     dict(stages=first['stages'][1:]),
                     dict(identity=dict(first['identity'], equal_biomes=False)),
                     dict(identity=dict(first['identity'], ordinary_blockstates_sha256='0'*64))]:
            self.write([dict(first, **edit), *self.rows[1:]])
            with self.assertRaises(ValueError):
                tick.read_final(self.path)

    def test_missing_age_or_duplicate_age(self):
        world = self.world(0)
        for extra in ['', 'age=-1', 'age=3\nage=4']:
            (world / 'level.dat').write_text('type=minecraft:normal\n' + extra)
            with self.assertRaises(ValueError):
                tick.world_age(world)

    def test_reversed_or_shared_worlds(self):
        self.write(self.rows)
        before, after = self.world(3), self.world(9)
        with self.assertRaisesRegex(ValueError, 'отдельная копия'):
            tick.compare_series(self.path, [before, before])
        with patch.object(tick, 'read_chunks', return_value=self.chunks(0)), patch.object(tick, 'Reader') as reader:
            reader.return_value.names = ['air']
            with self.assertRaisesRegex(ValueError, 'увеличиваться'):
                tick.compare_series(self.path, [after, before])
