import base64
import copy
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import numpy as np

import worldgen_flight_263 as flight
import worldgen_flight_map_263 as charts
import worldgen_replay_263 as replay


SEED = 1794642758868659387
ROUTE = {
    'seed': str(SEED), 'view': 8, 'fps': 24,
    'segments': [{'from': [-1, 84, 0, -180, 90], 'to': [1, 84, 0, -180, 90], 'frames': 3},
                 {'from': [0, 100, -1, 0, -43], 'to': [0, 100, -1, 0, -43], 'frames': 1}],
}


def fixture(name):
    samples = []
    for i, x in enumerate((-1, 0, 1, 0)):
        pose = [x, 84, 0, -180, 90] if i < 3 else [0, 100, -1, 0, -43]
        samples.append(dict(pose=pose, confirmed=pose.copy(), teleport=100+i, t=.5*i,
                            segment=i//3, index=i%3, frame=i, chunks=289, rgb_sha256=str(i)*64))
    return dict(server=name, status='complete', errors=[], client_exit=0, server_exit=0,
                seed=SEED, client_sha1=flight.CLIENT_SHA1, fps=24, view=8, acks=5, samples=samples,
                binary=flight.SERVER_SHA256 if name == 'vanilla' else 'c'*64, clip_sha256='e'*64)


class Cameras(unittest.TestCase):
    def setUp(self):
        self.v, self.m = fixture('vanilla'), fixture('mcsa')

    def compare(self):
        return flight.verify_cameras(self.v, self.m, SEED, ROUTE)

    def test_require_recorded_worlds_and_candidate_identity(self):
        with tempfile.TemporaryDirectory() as folder:
            roots = [Path(folder) / name for name in ('v', 'm')]
            rows = self.v, self.m
            coords = {(0, 0)}
            self.assertFalse(flight.verify_inputs(rows, roots, coords)['worlds_bound'])
            with self.assertRaises(ValueError):
                flight.verify_inputs(rows, roots, coords, require_worlds=True)
            for root, row, ext in zip(roots, rows, ('mca', 'mcs')):
                world = root / 'world'
                (world / 'region').mkdir(parents=True)
                (world / 'level.dat').write_bytes(b'level')
                (world / 'region' / f'r.0.0.{ext}').write_bytes(b'world')
                row['world_sha256'] = flight.world_hashes(world)
            binary = Path(folder) / 'candidate'
            binary.write_bytes(b'candidate')
            self.m['binary'] = flight.digest(binary)
            result = flight.verify_inputs(rows, roots, coords, binary, True)
            self.assertEqual(result['frames_in_area'], {'vanilla': 2, 'mcsa': 2})
            self.assertTrue(result['worlds_bound'] and result['candidate_checked'])
            binary.write_bytes(b'other')
            with self.assertRaises(ValueError):
                flight.verify_inputs(rows, roots, coords, binary)
            (roots[0] / 'world/region/r.0.0.mca').write_bytes(b'other')
            with self.assertRaises(ValueError):
                flight.verify_inputs(rows, roots, coords)
            del self.v['world_sha256']
            with self.assertRaises(ValueError):
                flight.verify_inputs(rows, roots, coords)

    def test_confirmed_yaw_wrap_and_segment_change(self):
        self.m['samples'][0]['confirmed'][3] = 180
        self.m['samples'][1]['confirmed'][0] = .00001
        report = self.compare()
        self.assertEqual(report['max_error_xyz_yaw_pitch'], [.00001, 0, 0, 0, 0])
        self.assertEqual((report['frames'], report['segments'], report['checked_route']), (4, 2, True))
        self.assertEqual(report['same_pixels_after_move'], dict(vanilla=[], mcsa=[]))

    def test_repeated_screen_with_new_position_is_reported(self):
        self.m['samples'][2]['rgb_sha256'] = self.m['samples'][1]['rgb_sha256']
        self.assertEqual(self.compare()['same_pixels_after_move']['mcsa'], [2])

    def test_cannot_substitute_either_build(self):
        self.v['binary'] = 'f'*64
        with self.assertRaises(ValueError):
            self.compare()
        self.v['binary'] = self.m['binary'] = flight.SERVER_SHA256
        with self.assertRaises(ValueError):
            self.compare()

    def test_incomplete_or_different_settings(self):
        changes = dict(server='vanilla', status='failed', errors=['connection'], client_exit=-9,
                       server_exit=False, seed=SEED+1, client_sha1='a'*40, fps=30, view=6,
                       acks=3, binary='c'*63, clip_sha256='z'*64)
        for key, value in changes.items():
            with self.subTest(field=key), self.assertRaises(ValueError):
                flight.verify_cameras(self.v, {**self.m, key: value}, SEED)

    def test_bad_frame(self):
        for key, value in [('segment', 3), ('index', 2), ('frame', 3), ('teleport', 100),
                           ('t', 0), ('t', float('nan')), ('chunks', 0), ('rgb_sha256', ''),
                           ('confirmed', None), ('confirmed', [0, 1, 2, 3]),
                           ('confirmed', [0, 84, 0, -180, 91]),
                           ('confirmed', [.0021, 84, 0, -180, 90]),
                           ('confirmed', [True, 84, 0, -180, 90]),
                           ('confirmed', [0, 84, 0, 10**500, 90]),
                           ('confirmed', [0, float('inf'), 0, -180, 90])]:
            with self.subTest(field=key), self.assertRaises(ValueError):
                row = copy.deepcopy(self.m)
                row['samples'][1][key] = value
                flight.verify_cameras(self.v, row, SEED)

    def test_shared_skip_fails_against_route(self):
        for row in (self.v, self.m):
            row['samples'].pop()
        with self.assertRaises(ValueError):
            self.compare()

    def test_different_journals_and_divergent_acknowledgements(self):
        self.m['samples'][0]['confirmed'][0] = -.9985
        self.v['samples'][0]['confirmed'][0] = -1.0015
        with self.assertRaisesRegex(ValueError, 'разное положение'):
            self.compare()
        self.m['samples'].pop()
        with self.assertRaisesRegex(ValueError, 'длина'):
            self.compare()

    def test_shared_wrong_waypoint(self):
        for row in (self.v, self.m):
            row['samples'][0]['pose'][1] = row['samples'][0]['confirmed'][1] = 80
        with self.assertRaisesRegex(ValueError, 'отклонение'):
            self.compare()

    def test_clip_digest_checked_before_probe(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(flight.subprocess, 'run') as probe:
            path = Path(tmp) / 'poses.mp4'
            path.write_bytes(b'changed')
            with self.assertRaises(ValueError):
                flight.verify_clip(path, self.m)
            probe.assert_not_called()

    def test_clip_checks_decoded_count_and_frame_rate(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(flight.subprocess, 'run') as probe:
            path = Path(tmp) / 'poses.mp4'
            path.write_bytes(b'test')
            self.m['clip_sha256'] = hashlib.sha256(path.read_bytes()).hexdigest()
            stream = dict(width=960, height=540, codec_type='video', codec_name='h264',
                          nb_read_frames='4', avg_frame_rate='24/1', time_base='1/12288')
            frames = [dict(best_effort_timestamp=512*i) for i in range(4)]
            for change in ({}, {'codec_name': 'hevc'}, {'avg_frame_rate': '25'}, {'nb_read_frames': '3'},
                           {'time_base': '1/1000'}):
                probe.return_value = subprocess.CompletedProcess(
                    [], 0, stdout=json.dumps({'streams': [{**stream, **change}], 'frames': frames}), stderr=b'')
                if change:
                    with self.assertRaises(ValueError):
                        flight.verify_clip(path, self.m)
                else:
                    self.assertEqual(flight.verify_clip(path, self.m), [960, 540])

    @unittest.skipUnless(shutil.which('ffmpeg') and shutil.which('ffprobe'), 'нужен FFmpeg')
    def test_lossless_capture_rejects_reordered_frames_with_fresh_video_digest(self):
        encoders = subprocess.check_output(['ffmpeg', '-v', 'error', '-encoders'], text=True)
        if 'libx264rgb' not in encoders:
            self.skipTest('нужен кодировщик без потерь libx264rgb')
        with tempfile.TemporaryDirectory() as tmp:
            frames = [bytes((i, 255-i, i*3))*256 for i in (0, 9, 20, 33)]
            for sample, data in zip(self.m['samples'], frames):
                sample['rgb_sha256'] = hashlib.sha256(data).hexdigest()
            for n, order in enumerate(((0, 1, 2, 3), (0, 2, 1, 3))):
                path = Path(tmp) / f'{n}.mp4'
                subprocess.run(['ffmpeg', '-v', 'error', '-nostdin', '-f', 'rawvideo', '-pix_fmt', 'rgb24',
                                '-s', '16x16', '-r', '24', '-i', 'pipe:0', '-c:v', 'libx264rgb',
                                '-threads', '1', '-crf', '0', str(path)],
                               input=b''.join(frames[i] for i in order), check=True, timeout=30)
                self.m['clip_sha256'] = flight.digest(path)
                self.assertEqual(flight.verify_clip(path, self.m), [16, 16])
                if n == 0:
                    self.assertEqual(flight.verify_clip(path, self.m, True), [16, 16])
                else:
                    with self.assertRaisesRegex(ValueError, 'кадре 1'):
                        flight.verify_clip(path, self.m, True)


class ClientReplay(unittest.TestCase):
    def test_combined_view_requires_the_same_flight_build_and_coverage(self):
        size = [960, 540]
        frozen = dict(ROUTE, freeze=True, hold=.225)
        plan = dict(seed=SEED, version='26.3', dimension='overworld', chunks=[[-1, 0], [0, 0]])
        first = dict(seed=SEED, size=size, route=dict(ROUTE, hold=.115),
                     terrain=dict(chunks=[dict(chunk=c) for c in reversed(plan['chunks'])]),
                     recordings={'mcsa': dict(binary='b'*64)}, evidence=dict(worlds_bound=True, rgb_verified=True))
        pair = dict(seed=SEED, size=size, camera=dict(frozen=True), final_worlds_bound=True, rgb_verified=True,
                    recordings={'777': dict(binary='b'*64)})
        replay.check_same_flight(first, frozen, plan, pair)
        for bad in (dict(first, seed=SEED+1), dict(first, size=[800, 600]), dict(first, route=None),
                    dict(first, route=dict(ROUTE, fps=30)), dict(first, route=dict(ROUTE, segments=[])),
                    dict(first, terrain=dict(chunks=[dict(chunk=[-1, 0])]*2)),
                    dict(first, recordings={'mcsa': dict(binary='a'*64)}),
                    dict(first, evidence=dict(worlds_bound=False, rgb_verified=True))):
            with self.assertRaises(ValueError):
                replay.check_same_flight(bad, frozen, plan, pair)
        for bad in (dict(pair, camera={}), dict(pair, final_worlds_bound=False), dict(pair, rgb_verified=False)):
            with self.assertRaises(ValueError):
                replay.check_same_flight(first, frozen, plan, bad)

    def test_replay_rejects_a_different_dimension_before_reading_any_save(self):
        plan = dict(version='26.3', seed=SEED, chunks=[[0, 0]], dimension='the_nether')
        with self.assertRaisesRegex(ValueError, 'overworld|обычном мире'):
            replay.verify(None, None, None, None, plan, ROUTE)

    def test_replay_rejects_links_to_source_and_shared_regions(self):
        plan = dict(version='26.3', seed=SEED, chunks=[[0, 0]], dimension='overworld')
        with tempfile.TemporaryDirectory() as folder:
            source, native, legacy = (Path(folder)/s for s in ('source', 'native', 'legacy'))
            for root in (source, native/'world'):
                (root/'region').mkdir(parents=True)
                (root/'region/r.0.0.mcs').write_bytes(b'same')
            legacy.mkdir()
            for target in (source, native/'world'):
                (legacy/'world').symlink_to(target, target_is_directory=True)
                with self.assertRaisesRegex(ValueError, 'отдельная копия'):
                    replay.verify(native, legacy, source, None, plan, ROUTE)
                (legacy/'world').unlink()
            (legacy/'world/region').mkdir(parents=True)
            region = legacy/'world/region/r.0.0.mcs'
            region.hardlink_to(native/'world/region/r.0.0.mcs')
            with self.assertRaisesRegex(ValueError, 'отдельная копия'):
                replay.verify(native, legacy, source, None, plan, ROUTE)
            region.unlink()
            region.write_bytes(b'same')
            flight.separate_worlds(source, native/'world', legacy/'world')

    def test_same_candidate_world_route_and_distinct_clients_required(self):
        source = {'level.dat': '0'*64, 'region/r.0.0.mcs': '3'*64}
        first = dict(fixture('mcsa'), protocol=777, starting_world=source)
        second = dict(fixture('mcsa'), protocol=774, client_sha1=replay.CLIENT_774, starting_world=source)
        def verify(row):
            return replay.verify_clients(first, row, SEED, ROUTE, source, first['binary'])
        self.assertEqual(verify(second)['frames'], 4)
        for field, value in (('starting_world', {}), ('binary', 'a'*64), ('client_sha1', flight.CLIENT_SHA1),
                             ('protocol', 777), ('server', 'vanilla')):
            with self.subTest(field=field), self.assertRaises(ValueError):
                verify({**second, field: value})
        with self.assertRaises(ValueError):
            replay.verify_clients(first, second, SEED, ROUTE, {'level.dat': 'c'*64}, first['binary'])
        frozen = dict(ROUTE, freeze=True)
        first['ticking'] = [[20.0, 1]]
        for state in ([], [[20, 1], [20, 0]], [[20, 0]]):
            with self.assertRaises(ValueError):
                replay.verify_clients(first, dict(second, ticking=state), SEED, frozen, source, first['binary'])
        second['ticking'] = [[20.0, 1]]
        self.assertTrue(replay.verify_clients(first, second, SEED, frozen, source, first['binary'])['frozen'])

    def test_fluid_can_change_below_unchanged_ground_and_negative_coordinate(self):
        at = (-2, -1)
        ids = np.zeros((384, 16, 16), dtype=np.uint16)
        ids[135, :, :] = 1
        top = charts.heights(ids != 0)
        biome = np.zeros((24, 4, 4, 4), dtype=int)
        changed = ids.copy()
        changed[77, 3, 5] = 2
        before, after = {at: (ids, biome, top, ids)}, {at: (changed, biome, top, changed)}
        result = replay.differences(['air', 'stone', 'water'], before, after)
        self.assertEqual(result['changes'], dict(block_names=1, block_states=1, same_name_state_changes=0,
                                                  biome_cells=0, ground_heights=0, top_heights=0))
        self.assertEqual(result['examples'], [dict(x=-27, y=13, z=-13, before='air', after='water',
                                                   before_state=0, after_state=2)])
        with self.assertRaises(ValueError):
            replay.differences(['air', 'stone', 'water'], before, {})

    def test_same_fluid_different_levels_are_visible_and_limited_to_twelve_examples(self):
        ids = np.ones((384, 16, 16), dtype=np.uint16)
        base = np.full_like(ids, 80)
        changed = base.copy()
        changed[0, 7, :] += 1
        def world(states):
            return {(1, -2): (ids, np.zeros(1536), charts.heights(ids != 0), states)}
        result = replay.differences(['air', 'water'], world(base), world(changed))
        self.assertEqual(result['changes'], dict(block_names=0, block_states=16, same_name_state_changes=16,
                                                  biome_cells=0, ground_heights=0, top_heights=0))
        self.assertEqual(len(result['examples']), 12)
        self.assertEqual(result['examples'][0], dict(x=16, y=-64, z=-25, before='water', after='water',
                                                     before_state=80, after_state=81))
        with self.assertRaisesRegex(ValueError, 'неполный'):
            replay.differences(['air', 'water'], world(base), world(changed[:1]))

    def test_same_state_cannot_resolve_to_two_materials(self):
        ids = np.zeros((384, 16, 16), dtype=np.uint16)
        def world(names):
            return {(0, 0): (names, np.zeros(1536), charts.heights(names != 0), ids)}
        with self.assertRaisesRegex(ValueError, 'разные блоки'):
            replay.differences(['air', 'stone'], world(ids), world(ids + 1))


class HeightMap(unittest.TestCase):
    def test_exact_counts_recomputed_before_material_grouping(self):
        at = (-1, 0)
        height = np.array([3, 5])
        a = {at: (np.array([1, 2]), np.array(['a', 'b']), height)}
        b = {at: (np.array([1, 3]), np.array(['b', 'b']), height)}
        rows = {at: dict(block_name_mismatches=1, biome_cell_mismatches=1, height_column_mismatches=0)}
        totals = {k: dict(compared=2, mismatches=n, exact_cells=2-n)
                  for k, n in [('block_names', 1), ('biome_cells', 1), ('top_non_air_heights', 0)]}
        self.assertEqual(charts.verify_totals(rows, a, b, totals), totals)
        bad = copy.deepcopy(totals)
        bad['biome_cells'].update(mismatches=0, exact_cells=2)
        with self.assertRaises(ValueError):
            charts.verify_totals(rows, a, b, bad)
        rows[at]['biome_cell_mismatches'] = 0
        with self.assertRaises(ValueError):
            charts.verify_totals(rows, a, b, bad)

    def test_sky_path_can_turn_around_corners_but_not_cross_map_edges(self):
        air = np.zeros((8, 8, 8), dtype=bool)
        air[2:, 3, 6] = True
        air[2, 3, 2:6] = True
        air[2:5, 3, 2] = True
        air[4, 3, 2:4] = True
        air[3, 0, 0] = True  # даже касание границы карты не означает выхода наверх
        air[3, 4, 5] = True  # диагональ
        air[7, 7, 7] = True  # отдельное воздушное пространство сверху
        result = charts.sky_connected(air)
        self.assertTrue(result[4, 3, 3])
        self.assertTrue(result[7, 7, 7])
        self.assertFalse(result[3, 0, 0])
        self.assertFalse(result[3, 4, 5])
        self.assertEqual(int(result.sum()), int(air.sum())-2)
        air[2, 3, 4] = False
        self.assertFalse(charts.sky_connected(air)[4, 3, 3])

    def test_roof_is_not_air(self):
        air = np.ones((3, 3, 3), dtype=bool)
        air[-1] = False
        self.assertFalse(charts.sky_connected(air).any())
        self.assertFalse(charts.sky_connected(np.zeros_like(air)).any())

    def test_composite_must_match_each_frame(self):
        sample = 'n:1 Y:0.99 U:0.99 V:0.99 All:0.99 (20.01)\nn:2 Y:1 U:1 V:1 All:1.00 (inf)\n'
        self.assertEqual(charts.check_similarity(sample, 2), .99)
        for bad in (sample.replace('0.99', '0.86'), sample.replace('n:2', 'n:1'),
                    sample.splitlines()[0], sample.replace('All:1.00', 'All:nan')):
            with self.assertRaises(ValueError):
                charts.check_similarity(bad, 2)

    def test_template_escapes_titles_and_restricts_local_files(self):
        bundle = dict(camera=dict(segments=1), x0=-16, z0=0, width=16, depth=16)
        page = charts.render_html(bundle, [-2, 0], None, ['</script><script>1</script>'])
        self.assertNotIn('</script><script>1', page)
        self.assertNotIn('__FLIGHT_DATA__', page)
        for f in ('../../video.mp4', 'https://example.net/x.mp4', 'file:///tmp/x.mp4'):
            with self.assertRaises(ValueError):
                charts.render_html(bundle, None, dict(name=f), None)
        with self.assertRaises(ValueError):
            charts.render_html(bundle, [0, 0], None, None)

    def test_client_movie_must_be_local_and_distinct(self):
        def page(other):
            bundle = dict(camera=dict(segments=1), clients=dict(video=dict(name=other)))
            return charts.render_html(bundle, None, dict(name='worlds.mp4'), None)
        self.assertIn('clients.mp4', page('clients.mp4'))
        for other in ['worlds.mp4', '../clients.mp4', 'https://example.net/movie.mp4', 'movie.mp4?bad']:
            with self.assertRaises(ValueError):
                page(other)

    def test_bounds_and_negative_coordinates(self):
        self.assertEqual(charts.bounds([(-1, -2), (0, -2)]), (-16, -32, 32, 16))
        for bad in ([], [(1, 0), (1, 0)], [(0, 0), (2, 0)], [(0, 0), (1, 1)],
                    [(i, 0) for i in range(257)]):
            with self.assertRaises(ValueError):
                charts.bounds(bad)

    def test_render_order_and_full_column_run(self):
        material = np.zeros((384, 2, 2), dtype=np.uint8)
        material[100:, 0, 1] = 3
        material[:382, 1, 0] = 11
        material[383, 1, 1] = 2
        encoded = np.frombuffer(base64.b64decode(charts.encode_section(material)), dtype='<u2')
        self.assertEqual(encoded[0], 384)
        expanded = np.repeat(encoded >> 9, encoded & 511).reshape((2, 2, 384))
        np.testing.assert_array_equal(expanded, material.transpose(1, 2, 0))

    def test_substrate_and_water(self):
        volume = np.zeros((384, 1, 3), dtype=np.uint8)
        volume[58, 0, 1] = charts.material('deepslate')
        volume[59, 0, 1] = charts.material('water')
        volume[-1, 0, 2] = charts.material('grass_block')
        self.assertEqual(charts.heights(volume != 0).tolist(), [[-65, -5, 319]])
        self.assertEqual(charts.heights(volume > 1).tolist(), [[-65, -6, 319]])
        self.assertEqual(charts.summarize([-6, 3, 5], [83, 3, 4]),
                         dict(mean=30., equal=1, maximum=89, peak=0, count=3, near=2, large=1))
