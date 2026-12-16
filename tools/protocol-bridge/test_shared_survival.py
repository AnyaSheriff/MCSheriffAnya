"""Автономные проверки измерений двух клиентов. Для запуска JAR не нужен."""

import json
from pathlib import Path
import struct
from types import SimpleNamespace
import unittest

from probe_shared_survival import Peer, check_station_result, event, integers
from probe_gameplay import packed, string
from shared_appearances import Appearances, REFERENCE, check_registry
from shared_effects import effect_rows
from shared_hud import EXH, REGEN, SAT, hud_update
from shared_motion import check_fall, check_ground, movement, run_fall
from shared_pats import ACK, EVENT, REQUEST, pat_frame
from shared_pickups import _collects
from shared_races import REGISTER, SELECT, STATE, race_frame
from shared_respawn import check_death, check_return
from shared_stations import check_vault_events
from shared_stonecutter import menu, visible_recipes
from smoke import varint


def row(name, payload, peer='Alice'):
    return dict(name=name, peer=peer, hex=payload.hex())


class SharedMotion(unittest.TestCase):
    @staticmethod
    def falling(version, entity=42):
        records = [dict(name='spawn_entity', entity=entity, entity_type=30, position=[1.5, 132., 2.5])]
        for i, dy in enumerate((0, -957, -3733, -6347, -8806, -11121, -13300, -15350, -17280, -19097, -20806)):
            delta = struct.pack('>hhh', 0, dy, 0)
            data = delta + b'\0' if version == 774 else (b'\2\3' if i else b'\0') + delta
            records.append(dict(name='rel_entity_move', entity=entity, movement_hex=data.hex()))
        xyz = struct.pack('>ddd', 1.5, 100., 2.5)
        sync = (b'\1\1' + xyz + b'\2' if version == 777 else
                xyz + bytes.fromhex('0000000000000000 bfb41205c28f5c29 0000000000000000'))
        records.append(dict(name='sync_entity_position', entity=entity,
                            movement_hex=(sync + bytes(8) + b'\1').hex()))
        return records

    def test_move_look_has_version_specific_ground_and_timing(self):
        old = bytes.fromhex('0001 fc43 ffff 80 7f 01')
        new = bytes.fromhex('03 03 0001 fc43 ffff 80 7f')
        for version, data, ticks in ((774, old, None), (777, new, 3)):
            self.assertEqual(movement(version, 'entity_move_look', data),
                             (ticks, (1, -957, -1), 1, (-128, 127)))
            for bad in [data + b'\0', *(data[:n] for n in range(len(data)))]:
                with self.subTest(version=version, data=bad), self.assertRaises(ValueError):
                    movement(version, 'entity_move_look', bad)
        for version, bad in ((774, old[:-1] + b'\2'), (777, b'\4' + new[1:])):
            with self.assertRaises(ValueError):
                movement(version, 'entity_move_look', bad)

    def test_fall_requires_exact_step_and_matching_spawn(self):
        for version in (774, 777):
            peer = SimpleNamespace(name='Alice', version=version)
            rows = self.falling(version)
            other = dict(rows[2], entity=13)
            self.assertEqual(check_fall(peer, [rows[1], *rows[:2], other, *rows[2:]]),
                             (42, rows[1:-1]))
            for bad in (rows[1:], [rows[0], *rows], rows[:-1], [*rows[:2], other, *rows[3:]],
                        [dict(rows[0], entity_type=29), *rows[1:]],
                        [*rows[:2], rows[3], rows[2], *rows[4:]]):
                with self.subTest(version=version, rows=bad), self.assertRaises(ValueError):
                    check_fall(peer, bad)

    def test_ground_checks_timing_ground_flag_speed_and_exactly_one_step(self):
        for version in (774, 777):
            peer = SimpleNamespace(name='Alice', version=version)
            rows = self.falling(version)
            sync = rows[-1]
            body = bytes.fromhex(sync['movement_hex'])
            malformed = [body[:-1], body[:-1]+b'\0', body+b'\0',
                         body[:-9]+struct.pack('>ffB', float('nan'), 0., 1)]
            if version == 777:
                malformed.extend([b'\0'+body[2:26]+body[-9:], b'\1\2'+body[2:],
                                  body[:26]+b'\3'+body[-9:]])
            else:
                malformed.append(body[:32]+struct.pack('>d', -0.0784)+body[40:])
            for bad in malformed:
                with self.subTest(version=version, bad=bad), self.assertRaises(ValueError):
                    check_fall(peer, [*rows[:-1], dict(sync, movement_hex=bad.hex())])
            turned = dict(sync, movement_hex=(body[:-9]+struct.pack('>ffB', 0., 15., 1)).hex())
            check_ground(peer, turned, rows[0]['position'], 2, False)
            with self.assertRaises(ValueError):
                check_ground(peer, turned, rows[0]['position'], 2, True)
    def test_exact_delta_cannot_hide_missing_time_or_early_landing(self):
        peer = SimpleNamespace(name='Alice', version=777)
        rows = self.falling(777)
        for prefix in ('00', '0200', '0201', '0303'):
            bad = dict(rows[2], movement_hex=prefix + rows[2]['movement_hex'][4:])
            with self.subTest(prefix=prefix), self.assertRaisesRegex(ValueError, 'шаг 1'):
                check_fall(peer, [*rows[:2], bad, *rows[3:]])

    def test_viewers_have_to_follow_the_same_mob(self):
        alice = SimpleNamespace(name='Alice', version=777, records=self.falling(777))
        bob = SimpleNamespace(name='Bob', version=774, records=[])
        entity = 42

        def append_records(*commands):
            if not commands[0].startswith('summon '):
                return
            alice.records.extend(self.falling(777))
            bob.records.extend(self.falling(774, entity))

        session = SimpleNamespace(clients=[alice, bob], command=append_records, report={},
                                  pump=lambda delay, ready: self.assertTrue(ready()), check_chat=lambda: None)
        run_fall(session)
        self.assertEqual(session.report['fall'], {'Alice': self.falling(777), 'Bob': self.falling(774)})
        entity = 43
        with self.assertRaisesRegex(ValueError, 'разное падение'):
            run_fall(session)

    def test_waits_for_both_contacts_and_keeps_incomplete_evidence(self):
        alice = SimpleNamespace(name='Alice', version=777, records=[])
        bob = SimpleNamespace(name='Bob', version=774, records=self.falling(774))
        current = self.falling(774)

        def partial(delay, ready):
            self.assertFalse(ready())
            alice.records.extend(self.falling(777))
            bob.records.extend([current[-1], *current[:-1], dict(current[-1], entity=13)])
            self.assertFalse(ready())
            raise TimeoutError

        session = SimpleNamespace(clients=[alice, bob], command=lambda *args: None,
                                  report={}, pump=partial)
        with self.assertRaises(TimeoutError):
            run_fall(session)
        self.assertEqual(session.report['fall']['Alice'], alice.records)
        self.assertEqual(session.report['fall']['Bob'], bob.records[len(current):])


class SharedSurvival(unittest.TestCase):
    def test_death_ui_and_both_chats_match_once_before_return(self):
        def text(value):
            return struct.pack('>H', len(value)) + value.encode('ascii')

        message = (b'\x0a\x08' + text('translate') + text('death.attack.genericKill')
                   + b'\x09' + text('with') + b'\x0a\x00\x00\x00\x01\x08'
                   + text('text') + text('Alice') + b'\0\0')

        def packets(body):
            return [row('death_combat_event', varint(130) + body), row('system_chat', body + b'\0'),
                    row('respawn', b''), row('system_chat', body + b'\0', 'Bob')]

        def check(rows):
            check_death(rows, 'Alice', 130, 'Bob')

        rows = packets(message)
        check(rows)
        check([rows[3], *rows[:3]])
        for bad in (rows[:-1], [*rows, rows[1]], [*rows, rows[3]], [rows[1], rows[0], *rows[2:]],
                    [rows[0], rows[2], rows[1], rows[3]], [*rows[:3], dict(rows[3], peer='Carol')],
                    [row('death_combat_event', varint(131) + message), *rows[1:]],
                    [*rows[:3], row('system_chat', message + b'\1', 'Bob')],
                    [rows[0], row('system_chat', message, 'Alice'), *rows[2:]],
                    packets(message[:-1]), packets(message + b'\0'), packets(message.replace(b'Alice', b'Other')),
                    packets(message.replace(b'genericKill', b'genericFall'))):
            with self.subTest(rows=bad), self.assertRaises(ValueError):
                check(bad)

    def test_respawn_keeps_personal_rotation_separate_from_world(self):
        body = string('minecraft:overworld') + packed(0, 100, 0)
        world = body + struct.pack('>ff', 65.5, -14.25)
        private = body + struct.pack('>ff', -71.25, 31.5)
        pos = [2.5, 100.1, 2.5, -71.25, 31.5]
        rows = [dict(name='respawn'), dict(name='position', position=pos)]
        self.assertEqual(check_return(rows, [world, world], 'personal', 1), pos)
        for bad in ([world], [world, private], [world, world[1:]], [world, world+b'\0']):
            with self.assertRaises(ValueError):
                check_return(rows, bad, 'personal', 1)
        for bad in (rows[::-1], rows[:1], rows + rows[-1:]):
            with self.assertRaises(ValueError):
                check_return(bad, [world, world], 'personal', 1)
        for i, value in ((0, 1.5), (1, 100.), (2, float('nan')), (3, 0.), (4, -25.5)):
            changed = pos.copy()
            changed[i] = value
            with self.assertRaises(ValueError):
                check_return([rows[0], dict(name='position', position=changed)], [world, world], 'personal', 1)

    def test_animal_textures_depend_on_client_not_only_on_login_success(self):
        def field(name, value):
            def s(text):
                return struct.pack('>H', len(text)) + text.encode()
            return b'\x08' + s(name) + s(value)
        prefix = string('minecraft:cow_variant') + b'\x01'
        key = string('minecraft:temperate')
        entry = key + b'\x01\x0a'
        older = prefix + entry + field('asset_id', 'minecraft:entity/cow/temperate_cow') + b'\0'
        newer = (prefix + entry + field('asset_id', 'minecraft:entity/cow/cow_temperate') +
                 field('baby_asset_id', 'minecraft:entity/cow/cow_temperate_baby') + b'\0')
        self.assertEqual(check_registry(older, 774), ('cow_variant', 1))
        self.assertEqual(check_registry(newer, 777), ('cow_variant', 1))
        for data, version in [(older, 777), (newer, 774), (older+b'\0', 774), (prefix+key+b'\0', 774),
                              (prefix[:-1]+b'\x02'+older[len(prefix):]*2, 774)]:
            with self.assertRaises(ValueError):
                check_registry(data, version)
        self.assertIsNone(check_registry(string('minecraft:other') + b'\xff', 774))

    def test_missing_appearance_registry_rejects_successful_login(self):
        mapping = ['mapper', {'mappings': {'0x07': 'registry_data'}}]
        schema = {'configuration': {'toClient': {'types': {'packet': ['container', [{'type': mapping}]]}}}}
        check = Appearances(schema, 774)
        self.assertFalse(check.observe(None, 3, b''))
        self.assertTrue(check.observe(None, 7, string('minecraft:other')))
        with self.assertRaisesRegex(ValueError, 'cow_variant'):
            check.finish()
        self.assertEqual(sum(len(row['names']) for row in REFERENCE.values()), 29)

    def test_pat_v2_does_not_confuse_other_fabric_channels(self):
        registration = b'\0'.join([REQUEST.encode(), ACK.encode()])
        self.assertEqual(pat_frame(string(REGISTER) + registration), (REGISTER, registration))
        self.assertIsNone(pat_frame(string(REGISTER) + SELECT.encode()))
        self.assertIsNone(pat_frame(string(EXH) + b'\0' * 4))
        self.assertEqual(pat_frame(string(EVENT) + b'\x88\1\x87\1'), (EVENT, b'\x88\1\x87\1'))
        for bad in (registration.split(b'\0')[0], registration + b'\0patpat:extra'):
            with self.assertRaises(ValueError):
                pat_frame(string(REGISTER) + bad)

    def test_race_frames_need_exact_registration_and_a_single_bounded_string(self):
        registration = string(REGISTER) + SELECT.encode()
        self.assertEqual(race_frame(registration), (REGISTER, None))
        self.assertIsNone(race_frame(string(REGISTER) + b'other:select'))
        self.assertIsNone(race_frame(string('other:state') + string('{}')))
        body = string(STATE) + string('{"open":true}')
        self.assertEqual(race_frame(body), (STATE, dict(open=True)))
        for bad in (registration + b'\0extra:channel', body + b'\0', body[:-1],
                    string(STATE) + string(' ' * 32768 + '{}')):
            with self.assertRaises(ValueError):
                race_frame(bad)

    def test_effect_rows_keep_order_and_exclude_the_other_connection(self):
        rows = [row('entity_effect', b'\x01\x16\x00\x01\x0e'),
                row('entity_effect', b'\x02\x16\x00\x01\x0e', 'Bob'),
                row('experience', b'\x00'), row('remove_entity_effect', b'\x01\x16')]
        self.assertEqual(effect_rows(rows, SimpleNamespace(name='Alice')),
                         [('entity_effect', '011600010e'), ('remove_entity_effect', '0116')])

    def test_hud_only_accepts_typed_and_bounded_updates(self):
        self.assertIsNone(hud_update(string('other:exhaustion') + b'\x01'))
        for channel, raw in [(SAT, bytes.fromhex('40a00000')), (EXH, bytes.fromhex('3e051eb8')),
                             (REGEN, b'\0'), (REGEN, b'\1')]:
            framed = string(channel) + raw
            self.assertEqual(hud_update(framed), (channel, raw))
            for bad in (framed[:-1], framed + b'\0'):
                with self.assertRaises(ValueError):
                    hud_update(bad)
        for value in (float('nan'), float('inf'), -1.0):
            with self.assertRaises(ValueError):
                hud_update(string(SAT) + struct.pack('>f', value))
        with self.assertRaises(ValueError):
            hud_update(string(REGEN) + b'\2')

    def test_vault_checks_the_first_transition_after_all_rewards_for_both_viewers(self):
        names = ('Alice', 'Bob')

        def verify(a, b, far=False):
            check_vault_events([dict(name='world_event', peer=who, effect=effect)
                                for who, trace in zip(names, (a, b)) for effect in trace], names, far)

        near = [3015, 3017, 3017, 3015]
        far = [3015, 3017, 3016]
        verify(near, near)
        verify(far, far, True)
        for bad in [far, near[:-1], [3015, 3015], [3015, 3017, 3016, 3015], near + [3016]]:
            with self.assertRaises(ValueError):
                verify(bad, bad)
        with self.assertRaises(ValueError):
            verify(near, [3015, 3017, 3015])

    def test_selected_originals_have_the_right_position_and_data(self):
        source = Path(__file__).with_name('testdata') / 'shared-survival-events.json'
        both = json.loads(source.read_text())
        self.assertEqual(set(both), {'774', '777'})
        for version in both.values():
            for name, effect in [('campfire', 1009), ('anvil', 1030), ('grindstone', 1042)]:
                body = bytes.fromhex(version['events'][name])
                fields = event(body)
                self.assertEqual((fields['effect'], fields['packed_position'], fields['data'],
                                  fields['global']), (effect, 2 << 12 | 100, 0, False))

    def test_no_trailing_collect_bytes_or_mismatched_entity_ids(self):
        self.assertEqual(integers(b'\x08\x01\x01', 3), (8, 1, 1))
        with self.assertRaises(ValueError):
            integers(b'\x08\x01\x01\x00', 3)
        peers = [SimpleNamespace(name=name, version=v,
                                 records=[dict(name='spawn_entity', entity=8, entity_type=6)])
                 for name, v in [('Alice', 774), ('Bob', 777)]]
        rows = [dict(peer=p.name, phase='arrow', name='collect', item=8, by=1, count=1) for p in peers]
        session = SimpleNamespace(clients=peers, report=dict(rows=rows))

        def find():
            return _collects(session, 'arrow', 0, [0, 0], 'arrow', 1)

        self.assertEqual(find(), (8, 1))
        for key in ('by', 'item', 'count'):
            old = rows[1][key]
            rows[1][key] = old + 1
            self.assertIsNone(find())
            rows[1][key] = old
        rows.append(rows[1].copy())
        self.assertIsNone(find())
        rows.pop()
        peers[1].records.clear()
        self.assertIsNone(find())

    def test_anvil_accepts_snapshots_and_slot_updates_but_not_stale_results(self):
        begin = row('open_window', b'\x01')
        for version, sword in [(774, 931), (777, 1045)]:
            result = b'\x01' + varint(sword) + b'\x01\0\x06\x08\0\x05Trial'
            snapshot = row('window_items', b'\x01\x08\x27' + bytes(38) + result + b'\0')
            slots = [row('set_slot', b'\x01\x09' + struct.pack('>h', slot) + item)
                     for slot, item in [(0, b'\0'), (2, b'\0'), (38, result)]]
            for end in [[snapshot], slots]:
                check_station_result([begin, *end], 'anvil', 'Alice', version)
                with self.assertRaises(ValueError):
                    check_station_result([begin, *end, row('set_slot', b'\x01\x0a\0\x26\0')],
                                         'anvil', 'Alice', version)
                with self.assertRaises(ValueError):
                    check_station_result([begin, *end, row('open_window', b'\x02')],
                                         'anvil', 'Alice', version)
                with self.assertRaises(ValueError):
                    check_station_result([begin, *end], 'grindstone', 'Alice', version)
                with self.assertRaises(ValueError):
                    check_station_result([begin, *end], 'anvil', 'Bob', version)

    def test_recipe_choice_order_and_count_use_each_versions_wire_layout(self):
        for v, display in [(774, b'\x03\x02' + varint(293)), (777, b'\x05' + varint(721) + b'\x02')]:
            expected = 293 if v == 774 else 721
            packet = b'\0\x01\x02\x01' + display + b'\0\0'
            self.assertEqual(visible_recipes(packet, v)[1], [(expected, 2)])
            for broken in [packet + b'\0', packet[:-1] + b'\x01', b'\0\x01\x00', b'\0\x01\x02\x01\x0a']:
                with self.assertRaises(ValueError):
                    visible_recipes(broken, v)

    def test_menu_uses_only_current_window_and_actor(self):
        peer = SimpleNamespace(name='Alice', window=4)
        rows = [row('window_items', b'\x04\x00\x02\x01\x01\0\0\0\0'),
                row('set_slot', b'\x04\x01\x00\x00\x00', 'Bob'),
                row('set_slot', b'\x03\x01\x00\x00\x00')]
        self.assertEqual(menu(rows, peer, 2), {0: (1, 1)})
        rows.append(row('set_slot', b'\x04\x02\x00\x00\x00'))
        self.assertEqual(menu(rows, peer, 2), {})
        with self.assertRaises(ValueError):
            menu(rows[1:], peer, 2)

    def test_client_markers_are_distinct_and_not_echoes(self):
        peer = object.__new__(Peer)
        peer.markers = set()
        for name in ['system_chat', 'disguised_chat']:
            peer.observe_packet(name, b'survival-check-000001 tail')
        peer.observe_packet('system_chat', b'survival-check-000002')
        peer.observe_packet('ping_display', b'survival-check-000003')
        self.assertEqual(peer.markers, {b'000001', b'000002'})
