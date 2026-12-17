"""Семантика проекции и кодирование действий без сторонних реализаций."""
import io
import json
from pathlib import Path
import struct
import subprocess
import tempfile
import unittest
from unittest.mock import patch
from analyze777 import Decoder, project_record, wind_burst_warnings
from record777 import aim_at, dig_status, make_recorder, protocol_rotation, validate, window_click_payload, pack_interact_location, velocity
from smoke import read_varint
from types import SimpleNamespace
from record777 import run_scenario_sides, aligned_start, select_start_tick
from record777 import Recorder, attribute_sample, check_sync_receipts, measure_speed, phase_constraint, sync_attributes


class AttributeSyncTests(unittest.TestCase):
    def test_setup_marker_requires_two_players_in_an_attribute_scenario(self):
        base = dict(setup=['!syncattrs'], second=True, attr_phase=True, actions=[])
        validate(base)
        for change in (dict(setup=['!syncattrs', '!syncattrs']), dict(second=False), dict(attr_phase=False),
                       dict(cleanup=['!syncattrs']), dict(setup=['!syncattrs 1']), dict(native_phase='mob_tracking')):
            with self.assertRaises(ValueError):
                validate(dict(base, **change))

    def test_alternating_retries_measure_both_players_even_after_last_respawn(self):
        attempts, delays = [], []
        sync_attributes(lambda i: {'tick': i if len(delays)<8 else 1}, delays.append, attempts)
        self.assertEqual(delays, [0, 1]*4)
        self.assertEqual(len(attempts), 9)
        self.assertEqual(phase_constraint(attempts[-1])['residue'], 1)
        with self.assertRaisesRegex(RuntimeError, 'after 8 respawns'):
            sync_attributes(lambda i: {'tick': i}, lambda _: None, [])
        for bad in ([], [{'tick': 1}, {'tick': 2}]):
            with self.assertRaises(ValueError):
                phase_constraint(bad)

    def test_speed_probe_resets_on_failure_instead_of_accepting_an_old_sample(self):
        commands = []
        peer = SimpleNamespace(entity=1, speed_attribute=(5,35), failure=None,
                               attribute_phase_receipts=[self.packet(1, .1, 4.5)])
        with patch('record777.time.monotonic', side_effect=[.5, 3., 3.]):
            with self.assertRaisesRegex(RuntimeError, 'no fresh attack_speed'):
                measure_speed(peer, 'Alice', commands.append, 0.)
        self.assertEqual(commands, ['attribute Alice minecraft:attack_speed base set 4.5',
                                    'attribute Alice minecraft:attack_speed base reset'])

    @staticmethod
    def packet(entity, at, value):
        payload = bytes([entity, 1, 5]) + struct.pack('>d', value) + b'\0'
        return dict(at=at, name='entity_update_attributes', hex=payload.hex())

    def example(self):
        receipts = [[], []]
        def measure(i, tick):
            at = tick*.05 + .02
            receipts[i].extend([self.packet(i+1, at, 4.5), self.packet(i+1, at+.15, 4.)])
            return dict(sent=at-.01, at=at, reset=at+.1, restored=at+.15, tick=tick)
        sync = dict(ids=[5,35], setup_clock=0., attempts=[[measure(0, 2), measure(1, 7)],
                    [measure(0, 16), measure(1, 24)]], final=[measure(0, 31), measure(1, 37)])
        constraint = phase_constraint(sync['final'])
        return dict(clock=0., start=45*.05, initial=[dict(entity=1), dict(entity=2)],
                    attribute_phase_receipts=receipts, phase_alignment=dict(verified=True,
                    attribute_sync=sync, constraints=[constraint], final_start_tick=45))

    def test_replay_checks_packets_player_identity_ticks_reset_and_final_start(self):
        check_sync_receipts(self.example(), (5,35), 2)
        for mutate in (
                lambda d: d['initial'][0].update(entity=3),
                lambda d: d['attribute_phase_receipts'][0].pop(0),
                lambda d: d['attribute_phase_receipts'][1].pop(),
                lambda d: d['attribute_phase_receipts'][0].append(d['attribute_phase_receipts'][0][0]),
                lambda d: d['phase_alignment']['attribute_sync']['final'][0].update(tick=33),
                lambda d: d['phase_alignment']['attribute_sync']['attempts'].pop(),
                lambda d: d['phase_alignment']['attribute_sync']['final'][1].update(sent=0.),
                lambda d: d['phase_alignment'].update(final_start_tick=46),
                lambda d: d.update(start=d['start']+.05)):
            raw = self.example()
            mutate(raw)
            with self.assertRaisesRegex(ValueError, 'attr_phase'):
                check_sync_receipts(raw, (5,35), 2)


class AttributeReceiptTests(unittest.TestCase):
    def test_partial_or_malformed_modifiers_cannot_confirm_speed(self):
        head = b'\2\1\5' + struct.pack('>d', 4.5) + b'\1'
        packet = head + b'\3a:b' + struct.pack('>dB', -1., 2)
        def speed(payload):
            return attribute_sample(payload, 2, (5, 35), base=4.5)
        self.assertTrue(speed(packet))
        for n in range(len(packet)):
            self.assertFalse(speed(packet[:n]), n)
        self.assertFalse(speed(packet[:-1] + b'\3'))
        self.assertFalse(speed(head + b'\3a:b' + struct.pack('>dB', float('nan'), 0)))
        self.assertFalse(speed(head + b'\x7f' + packet[len(head)+1:]))
        self.assertFalse(speed(packet + b'\0'))

    def recorder(self, recording):
        client = Recorder.__new__(Recorder)
        client.entity = 2
        client.speed_attribute = (5, 35)
        client.attribute_samples = []
        client.attribute_phase_receipts = []
        client.observing_sounds = client.calibrating = False
        client.recording = recording
        client.events, client.preroll = [], []
        return client

    def test_pre_start_phase_keeps_payload_at_same_actual_sample_time(self):
        payload = b'\2\1\5' + struct.pack('>d', 4.) + b'\0'
        client = self.recorder(False)
        with patch('record777.time.monotonic', return_value=12.5):
            client.observe_packet('entity_update_attributes', payload)
        self.assertEqual(client.attribute_samples, [12.5])
        self.assertEqual(client.attribute_phase_receipts,
                         [{'at': 12.5, 'name': 'entity_update_attributes', 'hex': payload.hex()}])
        self.assertEqual(client.events, [])
        self.assertEqual(client.preroll, [])

    def test_post_start_receipt_links_real_event_but_other_entity_is_not_phase(self):
        payload = b'\2\1\5' + struct.pack('>d', 4.) + b'\0'
        client = self.recorder(True)
        with patch('record777.time.monotonic', return_value=13.):
            client.observe_packet('entity_update_attributes', payload)
            client.observe_packet('entity_update_attributes', b'\3' + payload[1:])
        self.assertEqual(len(client.attribute_phase_receipts), 1)
        self.assertEqual(client.attribute_phase_receipts[0], client.events[0])
        self.assertEqual(len(client.events), 2)


class RecordingSequenceTests(unittest.TestCase):
    def args(self, folder, **changes):
        args=SimpleNamespace(data=folder,output=folder,version=777,isolate_vitals=True,
                             parallel=False,resume=False,core_only=False,skip_recorded_core=False)
        for key,value in changes.items():setattr(args,key,value)
        (folder/'entities.json').write_text('[{"id":30,"name":"cow"}]')
        scenario=folder/'tools/blackbox/scenarios/probe.json';scenario.parent.mkdir(parents=True);scenario.write_text('{"name":"probe"}')
        patched=patch('record777.ROOT',folder);patched.start();self.addCleanup(patched.stop)
        import hashlib
        args.manifests=[{'protocol':777,'isolate_vitals':True,'recorder_sha256':'a'*64,
                         'scenario_sha256':{'probe':hashlib.sha256(scenario.read_bytes()).hexdigest()},
                         'data_sha256':{'entities.json':hashlib.sha256((folder/'entities.json').read_bytes()).hexdigest()}}]
        return args

    def raw(self, **changes):
        raw=dict(scenario='probe',protocol=777,isolate_vitals=True,start=10,clock=0,recorder_sha256='a'*64,
                 initial=[{'entity':1}],clients=[{'events':[{'name':'position'}],'failure':None}])
        raw.update(changes)
        return raw

    def test_real_sequencing_passes_only_successful_fresh_official_and_its_file_hash(self):
        import hashlib
        with tempfile.TemporaryDirectory() as directory:
            folder=Path(directory);args=self.args(folder);calls=[]
            # Наличие старого файла не делает его опорой свежей последовательности.
            (folder/'probe-official.json').write_text(json.dumps(self.raw(start=-100)))
            def capture(*call,**kwargs):
                calls.append((call[0],call[7],kwargs['reference_sha256']))
                self.assertFalse(call[4].exists())
                # Реальный Recorder хранит пары entities как tuple; JSON даёт list.
                raw=self.raw(initial=[{'entity':1,'entities':[(42,30)]}],commands=[{'command':'before cleanup'}])
                call[4].write_text(json.dumps(raw))
                # Как в record: cleanup дополняет тот же список после JSONwrite.
                raw['commands'].append({'command':'cleanup mutation'})
                return raw
            with patch('record777.record',side_effect=capture):
                run_scenario_sides(args,{'name':'probe'},[('official',None,1),('ours',None,2)],{},None)
            self.assertIsNone(calls[0][1]);self.assertEqual(calls[1][1]['start'],10)
            self.assertEqual(calls[1][1]['initial'][0]['entities'],[[42,30]])
            self.assertEqual(calls[1][1]['commands'],[{'command':'before cleanup'}])
            self.assertEqual(calls[1][2],hashlib.sha256((folder/'probe-official.json').read_bytes()).hexdigest())

    def test_failed_official_with_partial_file_never_starts_ours(self):
        with tempfile.TemporaryDirectory() as directory:
            folder=Path(directory);args=self.args(folder);calls=[]
            (folder/'probe-official.json').write_text(json.dumps(self.raw(start=-100)))
            def fail(*call,**kwargs):
                calls.append(call[0]);self.assertFalse(call[4].exists())
                call[4].write_text(json.dumps(self.raw()))
                raise RuntimeError('late official cleanup failure')
            with patch('record777.record',side_effect=fail):
                with self.assertRaisesRegex(RuntimeError,'late official cleanup'):
                    run_scenario_sides(args,{'name':'probe'},[('official',None,1),('ours',None,2)],{},None)
            self.assertEqual(calls,[1])

    def test_successful_return_with_invalid_fresh_json_does_not_start_ours(self):
        with tempfile.TemporaryDirectory() as directory:
            folder=Path(directory);args=self.args(folder);calls=[]
            def capture(*call,**kwargs):
                calls.append(call[0]);call[4].write_text(json.dumps(self.raw(clients=[])))
                return self.raw()
            with patch('record777.record',side_effect=capture):
                with self.assertRaisesRegex(ValueError,'incomplete'):
                    run_scenario_sides(args,{'name':'probe'},[('official',None,1),('ours',None,2)],{},None)
            self.assertEqual(calls,[1])

    def test_parallel_both_sides_never_read_concurrent_reference(self):
        with tempfile.TemporaryDirectory() as directory:
            folder=Path(directory);args=self.args(folder,parallel=True)
            (folder/'probe-official.json').write_text('incomplete old JSON')
            def capture(*call,**kwargs):
                self.assertIsNone(call[7]);self.assertIsNone(kwargs['reference_sha256'])
                raw=self.raw();call[4].write_text(json.dumps(raw));return raw
            with patch('record777.record',side_effect=capture) as mocked:
                run_scenario_sides(args,{'name':'probe'},[('official',None,1),('ours',None,2)],{},None)
            self.assertEqual(mocked.call_count,2)

    def test_resume_and_core_only_require_complete_identical_saved_capture(self):
        for core_only in (False,True):
            with self.subTest(core_only=core_only),tempfile.TemporaryDirectory() as directory:
                folder=Path(directory);args=self.args(folder,resume=True,core_only=core_only)
                (folder/'probe-official.json').write_text(json.dumps(self.raw()))
                servers=[('ours',None,2)] if core_only else [('official',None,1),('ours',None,2)]
                def capture(*call,**kwargs):
                    self.assertEqual(call[7]['scenario'],'probe')
                    raw=self.raw();call[4].write_text(json.dumps(raw));return raw
                with patch('record777.record',side_effect=capture) as mocked:
                    run_scenario_sides(args,{'name':'probe'},servers,{},None,{'record_status':'complete'},args.manifests)
                    self.assertEqual(mocked.call_count,1)
                for previous,raw in [({'record_status':'failed'},self.raw()),
                                     ({'record_status':'complete'},self.raw(scenario='different')),
                                     ({'record_status':'complete'},self.raw(phase_alignment={'verified':False})),
                                     ({'record_status':'complete'},self.raw(clients=[{'events':[]}])),
                                     ({'record_status':'complete'},self.raw(clients=[{'events':[1],'failure':'disconnect'}]))]:
                    (folder/'probe-official.json').write_text(json.dumps(raw))
                    with patch('record777.record') as mocked:
                        with self.assertRaises(ValueError):
                            run_scenario_sides(args,{'name':'probe'},servers,{},None,previous,args.manifests)
                        mocked.assert_not_called()

    def test_saved_reference_rejects_changed_scenario_data_or_missing_old_manifest(self):
        with tempfile.TemporaryDirectory() as directory:
            folder=Path(directory);args=self.args(folder,resume=True,core_only=True)
            (folder/'probe-official.json').write_text(json.dumps(self.raw()))
            servers=[('ours',None,2)]
            with patch('record777.record') as mocked:
                with self.assertRaisesRegex(ValueError,'previous source/data manifest'):
                    run_scenario_sides(args,{'name':'probe'},servers,{},None,{'record_status':'complete'},[])
                for target in [folder/'entities.json',folder/'tools/blackbox/scenarios/probe.json']:
                    old=target.read_text();target.write_text(old+' ')
                    with self.assertRaisesRegex(ValueError,'previous source/data manifest'):
                        run_scenario_sides(args,{'name':'probe'},servers,{},None,{'record_status':'complete'},args.manifests)
                    target.write_text(old)
                mocked.assert_not_called()

    def test_skip_recorded_core_cannot_relabel_old_runtime_as_fresh(self):
        with tempfile.TemporaryDirectory() as directory:
            folder=Path(directory);args=self.args(folder,resume=True,core_only=True,skip_recorded_core=True)
            (folder/'probe-ours.json').write_text(json.dumps(self.raw()))
            (folder/'probe-official.json').write_text(json.dumps(self.raw()))
            with patch('record777.record') as mocked:
                with self.assertRaisesRegex(ValueError,'per-file runtime identity'):
                    run_scenario_sides(args,{'name':'probe'},[('ours',None,2)],{},None,{'record_status':'complete'},args.manifests)
                mocked.assert_not_called()

    def test_attribute_and_mob_alignment_is_joint_or_explicitly_fails(self):
        # Исходный+1 сохранил бы60цикл, но тихо испортил бы уже выбранную2фазу.
        mob={'source':'mob_tracking','period':60,'residue':1}
        with self.assertRaisesRegex(ValueError,'incompatible recording phases'):
            aligned_start(120,[{'source':'player_attributes','period':2,'residue':0},mob])
        self.assertEqual(aligned_start(120,[mob]),121)
        self.assertEqual(aligned_start(120,[{'source':'player_attributes','period':2,'residue':1},mob]),121)
        self.assertEqual(aligned_start(121,[{'period':2,'residue':0},{'period':60,'residue':0}]),180)
        self.assertEqual(aligned_start(120,[{'period':2,'residue':0},{'period':60,'residue':0}]),120)

    def test_actual_phase_selection_applies_all_by_default_and_exposes_opted_in_attribute_phase(self):
        attribute={'source':'player_attributes','period':2,'residue':1,'sample_tick':8225}
        mob={'source':'mob_tracking','period':60,'residue':54,'current_origin_tick':8256,'reference_origin_tick':8000}
        def evidence(rows):return {'initial_start_tick':8393,'reference_sha256':'a'*64,'constraints':rows}
        default=evidence([attribute,mob])
        with self.assertRaisesRegex(ValueError,'incompatible recording phases'):
            select_start_tick(default,'all','ours',8256)
        self.assertFalse(default['verified']);self.assertEqual(default['observed_constraints'],[])
        selected=evidence([attribute,mob])
        final=select_start_tick(selected,'mob_tracking','ours',8256)
        self.assertEqual(final,8394);self.assertEqual(selected['constraints'],[mob])
        self.assertEqual(selected['applied_constraints'],[mob]);self.assertTrue(selected['verified'])
        observed=selected['observed_constraints'];self.assertEqual(len(observed),1)
        self.assertEqual(observed[0]['source'],'player_attributes');self.assertEqual(observed[0]['residue'],1)
        self.assertTrue(observed[0]['reason']);self.assertNotEqual(final%2,attribute['residue'])
        natural={'initial_start_tick':8393,'reference_sha256':None,'constraints':[attribute]}
        self.assertEqual(select_start_tick(natural,'mob_tracking','official',8256),8393)
        self.assertEqual(natural['constraints'],[]);self.assertEqual(natural['observed_constraints'][0]['source'],'player_attributes')
        compatible=evidence([dict(attribute,residue=0),mob])
        self.assertEqual(select_start_tick(compatible,'all','ours',8256),8394)
        self.assertEqual(len(compatible['applied_constraints']),2)

    def test_legacy_775_keeps_attribute_alignment_under_native_only_sweep_policy(self):
        evidence={'initial_start_tick':120,'reference_sha256':None,
                  'constraints':[{'source':'player_attributes','period':2,'residue':1}]}
        self.assertEqual(select_start_tick(evidence,'mob_tracking','ours',None,version=775),121)
        self.assertEqual(evidence['policy'],'all');self.assertEqual(evidence['declared_policy'],'mob_tracking')
        self.assertEqual(evidence['observed_constraints'],[]);self.assertTrue(evidence['verified'])

    def test_opted_in_phase_selection_never_falls_back_without_reference_or_origins(self):
        mob={'source':'mob_tracking','period':60,'residue':54,'reference_origin_tick':8000}
        attribute={'source':'player_attributes','period':2,'residue':1}
        for side,current,sha,rows in [('ours',None,'a'*64,[mob]),('ours',8256,None,[mob]),
                                       ('ours',8256,'a'*64,[]),('ours',8256,'a'*64,[{'source':'mob_tracking','period':60,'residue':54}]),
                                       ('official',None,None,[]),(None,8256,None,[])]:
            with self.subTest(side=side,current=current,sha=sha,rows=rows):
                evidence={'initial_start_tick':8393,'reference_sha256':sha,'constraints':[attribute]+rows}
                with self.assertRaises(ValueError):select_start_tick(evidence,'mob_tracking',side,current)
                self.assertFalse(evidence['verified'])
        with self.assertRaisesRegex(ValueError,'unknown native_phase'):
            select_start_tick({'initial_start_tick':0,'constraints':[]},'typo')

    def test_sweep_policy_preserves_existing_comparison_scope_and_combat_actions(self):
        scenario=json.loads((Path(__file__).parent/'scenarios/pvp-sweep.json').read_text());validate(scenario)
        self.assertEqual(scenario['native_phase'],'mob_tracking');self.assertTrue(scenario['track_mobs'])
        self.assertFalse(scenario.get('track_second'));self.assertFalse(scenario.get('track_second_attributes'))
        self.assertEqual(scenario['actions'],[{'after':0,'attack':True,'bot':2}])
        self.assertIn('summon cow $(4.5,0,3.5) {NoAI:1b}',scenario['setup'])
        attributes=[row for row in scenario['random'] if row['match']=='^sv (other entity_update_attributes|Attributes )']
        self.assertEqual(len(attributes),1);self.assertEqual(attributes[0]['type'],'count')
        self.assertEqual(attributes[0]['range'],[0,8]);self.assertIs(attributes[0]['anytick'],True)
        invalid=dict(scenario,native_phase='typo')
        with self.assertRaisesRegex(ValueError,'unknown native_phase'):validate(invalid)
        invalid=dict(scenario,track_mobs=False)
        with self.assertRaisesRegex(ValueError,'requires track_mobs'):validate(invalid)
        with self.assertRaisesRegex(ValueError,'explicit align'):validate(dict(scenario,align=2))



class WindBurstTests(unittest.TestCase):
    @staticmethod
    def hit(y):
        return dict(at=8, action={'attack': True}, pose=[3.5, y, 1.5, 0, 0])

    @staticmethod
    def burst(peer, y, at=9):
        return dict(client=peer, name='explosion', at=at, value=dict(center=dict(x=3.5, y=y, z=1.5)))

    def test_exact_centre_for_each_record_and_each_recipient(self):
        for y in (-56.59260451635713, 1.890448):
            record = dict(sent=[self.hit(y)])
            first = self.burst(0, y)
            self.assertEqual(wind_burst_warnings(record, [first], 1), [])
            self.assertEqual(wind_burst_warnings(record, [first, self.burst(1, y)], 2), [])
            for offset in (-0.1, 0.00001):
                warnings = wind_burst_warnings(record, [first, self.burst(1, y + offset)], 2)
                self.assertEqual(len(warnings), 1)
                self.assertIn('Игрок 2', warnings[0])

    def test_one_attack_and_one_burst_per_peer_after_it(self):
        hit, burst = self.hit(3.0), self.burst(0, 3.0)
        for sent in ([], [hit, hit], [dict(hit, pose=None)]):
            self.assertTrue(wind_burst_warnings(dict(sent=sent), [burst], 1))
        record = dict(sent=[hit])
        self.assertTrue(wind_burst_warnings(record, [burst], 2))
        self.assertTrue(wind_burst_warnings(record, [burst, burst], 1))
        self.assertTrue(wind_burst_warnings(record, [self.burst(0, 3.0, at=7)], 1))


class HarnessTests(unittest.TestCase):
    def test_respawn_clock_update_is_checked_against_elapsed_server_ticks(self):
        protocol={'types':{},'play':{'toClient':{'types':{'packet_respawn':['container',[]],'packet_update_time':['container',[
            {'name':'age','type':'i64'}]]}},'toServer':{'types':{}}}}
        with tempfile.TemporaryDirectory() as folder:
            data=Path(folder)
            for name in ('items','entities','blocks'):(data/f'{name}.json').write_text('[]')
            def project(age, delta, *, respawn=False, third=False):
                def clock(tick, at):
                    return dict(name='update_time',at=at,hex=struct.pack('>q',tick).hex())
                events=[clock(100,0),clock(age,delta)]
                if respawn: events.insert(0,dict(name='respawn',at=-.001,hex=''))
                if third: events.append(clock(age,delta+.005))
                record={'protocol':777,'origin':[100,-59,100],'initial':[{'entity':1}], 'start':0,'sent':[],
                        'clients':[{'events':events}]}
                warnings=[]
                scenario=dict(name='pvp-mace-heavy',record_ticks=12)
                with patch('sys.stderr',new_callable=io.StringIO) as stderr:
                    errors=project_record(record,Decoder(protocol),scenario,data,data/'test-events.json',{},warnings)
                self.assertEqual(errors,[])
                self.assertEqual(bool(warnings), 'робот отстаёт' in stderr.getvalue())
                return warnings
            self.assertEqual(project(102,.101),[])
            self.assertEqual(project(115,.751),[])
            self.assertEqual(project(100,.011,respawn=True),[])
            self.assertEqual(len(project(100,.011)),1)
            self.assertEqual(len(project(100,.011,respawn=True,third=True)),1)
            self.assertEqual(len(project(100,.052,respawn=True)),1)
            for age in (100,99,120):
                self.assertEqual(len(project(age,.101)),1)

    def test_respawn_uses_advertised_overworld_surface_then_returns_to_arena(self):
        class Socket:
            def setsockopt(self, *args): pass
        protocol = {'play': {direction: {'types': {'packet': ['container', [
            {'type': ['mapper', {'mappings': {}}]}]]}} for direction in ('toClient','toServer')}}
        def case(y, *, advertised=None, x=3.5, arena=(100,100), death=True, version=777, dimension='overworld', late=False, stale=False):
            c = make_recorder(Socket(), protocol, version)
            c.arena = arena
            c.flying = False
            c.recording = True
            name = ('minecraft:' + dimension).encode()
            level = int(y) if advertised is None else advertised
            packet = bytes([len(name)]) + name + struct.pack('>Qff', level & 4095, 0, 0)
            if stale:
                c.observe_packet('spawn_position', packet)
            if death:
                c.observe_packet('update_health', struct.pack('>fBf', 0., 20, 5.))
            c.observe_packet('respawn', b'')
            if not late and not stale:
                c.observe_packet('spawn_position', packet)
            c.position = [x, float(y), -5.5, 0., 0.]
            c.confirm_teleport(7, c.position)
            if late:
                c.observe_packet('spawn_position', packet)
            return c
        with patch('record777.Client.send'):
            for y in (1, -60):
                for late in (False, True):
                    c = case(y, late=late)
                    for _ in range(41):
                        c.send('tick_end')
                    self.assertEqual(c.ground_level(), y)
                    self.assertEqual([(m['position']['y'],m['onGround']) for m in c.moves], [(y, True)]*3)
                    c.position = [103.5, -51., 101.5, 0., 0.]
                    c.confirm_teleport(8, c.position)
                    for _ in range(4):
                        c.send('tick_end')
                    self.assertEqual(c.ground_level(), -59.)
                    self.assertGreater(c.position[1], -59.)
                    self.assertLess(c.position[1], -51.)
                    self.assertFalse(c.moves[-1]['onGround'])
            for kw in [dict(advertised=2),dict(arena=(0,0)),dict(x=21.5),dict(death=False),
                       dict(version=775),dict(dimension='the_end'),dict(stale=True)]:
                with self.subTest(**kw):
                    self.assertEqual(case(1, **kw).ground_level(), -59.)

    def test_stationary_client_keeps_twenty_tick_heartbeat_and_moves_immediately(self):
        class Socket:
            def setsockopt(self,*args):pass
        protocol={'play':{direction:{'types':{'packet':['container',[{'type':['mapper',{'mappings':{}}]}]]}} for direction in ('toClient','toServer')}}
        client=make_recorder(Socket(),protocol,777)
        client.position=[3.5,-59.,3.5,0.,0.]
        sent=[]
        with patch('record777.Client.send',lambda self,name,payload=b'':sent.append((name,payload))):
            for _ in range(21):client.send('tick_end')
            self.assertEqual(sum(n=='tick_end' for n,p in sent),21)
            self.assertEqual(sum(n=='position_look' for n,p in sent),2)
            client.position[0]+=1
            client.send('tick_end')
            self.assertEqual(sum(n=='position_look' for n,p in sent),3)

    def test_noai_tracking_probes_are_silent_and_have_two_complete_periods_without_combat(self):
        # Точная команда запрещает скрытый урон/движение и случайные допуски:
        # измеряем появление и два периода слежения, а не голос NoAI.
        for parity,after in [('even',30),('odd',31)]:
            with self.subTest(parity=parity):
                scenario=json.loads((Path(__file__).parent/f'scenarios/mob-forced-update-{parity}.json').read_text())
                validate(scenario)
                self.assertEqual(scenario['name'],f'mob-forced-update-{parity}')
                self.assertEqual(scenario['record_ticks'],165)
                self.assertTrue(scenario['track_mobs'])
                self.assertEqual(scenario['actions'],[{'after':after,'cmd':'summon cow $(4.5,0,3.5) {NoAI:1b,Silent:1b}'}])
                self.assertGreaterEqual(scenario['record_ticks']-after,120)
                self.assertNotIn('random',scenario)
                self.assertEqual(scenario['setup'],['difficulty normal','gamerule natural_health_regeneration false',
                                                  'gamemode creative $(bot)','kill @e[type=cow,distance=..48]'])

    def test_bot_radians_and_block_aim_use_protocol_degrees(self):
        import math
        self.assertEqual(protocol_rotation(0,0),[180.,0.])
        self.assertEqual(protocol_rotation(math.pi,-math.pi/2),[0.,90.])
        class Actor:
            position=[3.5,0.,3.5,180.,0.]
        actor=Actor()
        aim_at(actor,[3.5,1.62,4.5])
        self.assertEqual(actor.position[3:],[0.,0.])
        aim_at(actor,[3.5,.62,3.5])
        self.assertEqual(actor.position[3:],[0.,90.])

    def test_scenario_dig_actions_use_the_observed_wire_enum(self):
        self.assertEqual([dig_status(n,775) for n in range(8)],list(range(8)))
        self.assertEqual([dig_status(n,777) for n in range(8)],[0,2,3,4,5,6,7,8])
        for n in (-1,8):
            with self.assertRaises(ValueError):dig_status(n,777)

    def test_projection_keeps_the_original_bots_ten_tick_tail(self):
        with tempfile.TemporaryDirectory() as folder:
            data=Path(folder)
            for name in ('items','entities','blocks'):(data/f'{name}.json').write_text('[]')
            scenario=json.loads((Path(__file__).parent/'scenarios/pvp-fist.json').read_text())
            record={'initial':[{'entity':1},{'entity':2}],'clients':[{'events':[]},{'events':[]}],'start':0,'sent':[]}
            decoder=Decoder({'types':{},'play':{'toClient':{'types':{}},'toServer':{'types':{}}}})
            output=data/'events.json'
            self.assertEqual(project_record(record,decoder,scenario,data,output,{}),[])
            self.assertEqual(json.loads(output.read_text())['window']['last'],scenario['record_ticks']+10)

    def test_projection_and_comparison_keep_the_movement_interval(self):
        def packet(**fields):
            return ['container', [dict(name=name, type=kind) for name, kind in fields.items()]]
        packets = {
            'packet_spawn_entity': packet(entityId='varint', type='varint', x='f64', y='f64', z='f64'),
            'packet_rel_entity_move': packet(entityId='varint', move='entityDelta'),
            'packet_entity_move_look': packet(entityId='varint', move='entityDelta', yaw='i8', pitch='i8'),
        }
        position_type = ['mapper', dict(type='varint', mappings={'0': 'linear', '1': 'stepped'})]
        step = packet(x='f64', y='f64', z='f64', tickOffset='varint')
        fields = dict(linear=packet(x='f64', y='f64', z='f64'),
                      stepped=packet(steps=['array', dict(countType='varint', type=step)]))
        sync = packet(entityId='varint', positionType=position_type, yaw='f32', pitch='f32', onGround='bool')
        sync[1].insert(2, dict(anon=True, type=['switch', dict(compareTo='positionType', fields=fields)]))
        packets['packet_sync_entity_position'] = sync
        decoder = Decoder({'types': {}, 'play': {'toClient': {'types': packets}, 'toServer': {'types': {}}}})
        tools = Path(__file__).parent
        scenario = json.loads((tools/'scenarios/mob-timed-fall-777.json').read_text())
        with tempfile.TemporaryDirectory() as folder:
            data = Path(folder)
            for name in ('items', 'blocks'):
                (data/f'{name}.json').write_text('[]')
            (data/'entities.json').write_text('[{"id": 30, "name": "cow"}]')
            def project(ticks, label='sample', landing=2):
                flags = bytes([0] if ticks is None else [2, ticks])
                delta = bytes([42]) + flags + struct.pack('>hhh', 0, -957, 0)
                point = struct.pack('>ddd', 101.5, -59., 101.5)
                contact = b'\0' + point if landing is None else b'\1\1' + point + bytes([landing])
                events = [
                    dict(at=.01, name='spawn_entity', hex=struct.pack('>BBddd', 42, 30, 101.5, -27., 101.5).hex()),
                    dict(at=.15, name='rel_entity_move', hex=delta.hex()),
                    dict(at=.3, name='entity_move_look', hex=(delta + bytes([64, 224])).hex()),
                    dict(at=.4, name='sync_entity_position', hex=(bytes([42])+contact+struct.pack('>ffB', 90., 0., 1)).hex()),
                ]
                record = dict(protocol=777, origin=[100, -59, 100], initial=[{'entity': 1}],
                              clients=[dict(events=events)], start=0,
                              sent=[dict(at=0, tick=0, action=scenario['actions'][0])])
                path = data/f'{label}-{ticks}.json'
                self.assertEqual(project_record(record, decoder, scenario, data, path, {}), [])
                events = json.loads(path.read_text())['events']
                moves = [e for e in events if e.get('what') == 'move']
                touch, = [e for e in events if e.get('what') == 'sync']
                self.assertEqual((touch.get('tickOffset'), touch['at'], touch['ground']), (landing, [1.5, 0, 1.5], True))
                self.assertEqual([(e.get('tickOffset'), e['d']) for e in moves], [(ticks, [0, -957, 0])]*2)
                self.assertEqual((moves[-1]['yaw'], moves[-1]['pitch']), (64, -32))
                return path
            reference = project(3, 'reference')
            for ticks in (None, 0, 1, 3):
                result = subprocess.run(['node', tools/'compare.js', scenario['name'], '--files', reference, project(ticks)],
                                        text=True, capture_output=True, check=False)
                difference = 0 if ticks == 3 else 2
                self.assertEqual(result.returncode, int(difference != 0), result.stderr)
                self.assertIn(f'Нет у нас: {difference}. Лишнее у нас: {difference}.', result.stdout, result.stderr)
            for landing in (None, 0, 1, 2, 3):
                result = subprocess.run(['node', tools/'compare.js', scenario['name'], '--files',
                                         reference, project(3, 'landing', landing)],
                                        text=True, capture_output=True, check=False)
                difference = int(landing != 2)
                self.assertEqual(result.returncode, difference, result.stderr)
                self.assertIn(f'Нет у нас: {difference}. Лишнее у нас: {difference}.', result.stdout, result.stderr)

    def test_jukebox_projection_uses_the_advertised_song_name(self):
        from record777 import pack_position
        protocol={'types':{},'play':{'toClient':{'types':{'packet_world_event':['container',[
            {'name':'effectId','type':'i32'},{'name':'location','type':['bitfield',[
                {'name':'x','size':26,'signed':True},{'name':'z','size':26,'signed':True},{'name':'y','size':12,'signed':True}]]},
            {'name':'data','type':'i32'},{'name':'global','type':'bool'}]]}},'toServer':{'types':{}}}}
        with tempfile.TemporaryDirectory() as folder:
            data=Path(folder)
            for name in ('items','entities','blocks'):(data/f'{name}.json').write_text('[]')
            scenario=dict(name='jukebox-disc',record_ticks=1)
            def project(songs,index):
                payload=struct.pack('>i',1010)+pack_position([100,-59,100])+struct.pack('>i?',index,False)
                record={'protocol':777,'origin':[100,-59,100],'initial':[{'entity':1}], 'start':0,'sent':[],
                    'clients':[{'events':[dict(at=0,name='world_event',hex=payload.hex())],
                                'registry_names':{'minecraft:jukebox_song':songs}}]}
                output=data/'events.json'
                errors=project_record(record,Decoder(protocol),scenario,data,output,{})
                return errors,json.loads(output.read_text())['events']
            official=project(['minecraft:bounce','minecraft:cat'],1)
            core=project(['minecraft:cat','minecraft:bounce'],0)
            self.assertEqual(official,core)
            self.assertEqual(official[0],[])
            self.assertEqual(official[1][0]['data'],'song:minecraft:cat')
            self.assertNotEqual(official,project(['minecraft:cat','minecraft:bounce'],1))
            self.assertTrue(project(['minecraft:cat'],-1)[0])
            self.assertTrue(project(['minecraft:cat'],1)[0])
            self.assertTrue(project(None,0)[0])

    def test_optional_anonymous_nbt_end_and_compound(self):
        decoder=Decoder({'types':{},'play':{'toClient':{'types':{}}}})
        self.assertIsNone(decoder.read(io.BytesIO(b'\0'),'anonOptionalNbt'))
        self.assertEqual(decoder.read(io.BytesIO(b'\x0a\x01\0\x01x\x07\0'),'anonOptionalNbt'),{'x':7})

    def test_interact_location_matches_original_bot(self):
        x,y,z = velocity(io.BytesIO(pack_interact_location()))
        self.assertEqual((x,z),(0.,0.))
        self.assertAlmostEqual(y,.35,delta=1/16383)

    def test_packed_position_signed(self):
        decoder=Decoder({'types':{},'play':{'toClient':{'types':{}}}})
        schema=['bitfield',[{'name':'x','size':26,'signed':True},{'name':'z','size':26,'signed':True},{'name':'y','size':12,'signed':True}]]
        raw=(((-12)&0x3ffffff)<<38)|(108<<12)|((-59)&0xfff)
        self.assertEqual(decoder.read(io.BytesIO(raw.to_bytes(8,'big')),schema),{'x':-12,'z':108,'y':-59})

    def test_teleport_confirmation_version(self):
        class Socket:
            def setsockopt(self,*args):pass
        protocol={'play':{direction:{'types':{'packet':['container',[{'type':['mapper',{'mappings':{}}]}]]}} for direction in ('toClient','toServer')}}
        for version,length in ((775,1),(777,33)):
            client=make_recorder(Socket(),protocol,version);sent=[]
            client.send=lambda name,payload:sent.append((name,payload))
            client.confirm_teleport(1,[0.,0.,0.,0.,0.])
            self.assertEqual(len(sent[0][1]),length)

    def test_repeated_dead_health_does_not_queue_two_respawns(self):
        class Socket:
            def setsockopt(self,*args):pass
        protocol={'play':{direction:{'types':{'packet':['container',[{'type':['mapper',{'mappings':{}}]}]]}} for direction in ('toClient','toServer')}}
        client=make_recorder(Socket(),protocol,777);sent=[]
        client.send=lambda name,payload=b'':sent.append((name,payload))
        for health in (0.,0.,20.,0.):
            client.observe_packet('update_health',struct.pack('>f',health)+b'\x14'+struct.pack('>f',5.))
        self.assertEqual(sent,[('client_command',b'\0'),('client_command',b'\0')])

    def test_destroyed_entities_are_not_attack_targets(self):
        class Socket:
            def setsockopt(self,*args):pass
        protocol={'play':{direction:{'types':{'packet':['container',[{'type':['mapper',{'mappings':{}}]}]]}} for direction in ('toClient','toServer')}}
        client=make_recorder(Socket(),protocol,777)
        client.entities=[(12,1),(13,1)];client.targets=[12,13]
        client.observe_packet('entity_destroy',b'\x01\x0c')
        self.assertEqual(client.entities,[(13,1)])
        self.assertEqual(client.targets,[13])

    def test_window_scenario_and_revision_encoding(self):
        scenario=json.loads((Path(__file__).parent/'scenarios/shield-banner-craft.json').read_text())
        validate(scenario)
        payload=io.BytesIO(window_click_payload(7,300,{'slot':37,'button':1,'mode':0}))
        self.assertEqual((read_varint(payload.read),read_varint(payload.read)),(7,300))
        self.assertEqual(struct.unpack('>hb',payload.read(3)),(37,1))
        self.assertEqual(read_varint(payload.read),0)
        self.assertEqual(payload.read(),b'\0\0')

    def test_original_handler_flags_and_observer(self):
        with tempfile.TemporaryDirectory() as folder:
            root=Path(folder)
            for name in ('items','entities','blocks'):(root/f'{name}.json').write_text('[]')
            scenario=root/'scenario.json';raw=root/'raw.json';output=root/'events.json'
            payload={'initial':[{'entity':1},{'entity':2}],'start':0,'sent':[{'at':0,'tick':0,'action':{'attack':True}}],'last':40,
                     'packets':[{'client':i,'at':.05,'name':'update_health','value':{'health':19-i,'food':20,'foodSaturation':5}} for i in range(2)]}
            payload['packets'].append({'client':0,'at':.05,'name':'tile_entity_data','value':{'location':{'x':100,'y':-59,'z':100},'action':4,'nbtData':{'note':1}}})
            raw.write_text(json.dumps(payload))
            for flags,expected in (({},[]),({'track_self':True},['Set Health health=19 food=20 saturation=5']),({'track_second':True},['b: Set Health health=18 food=20 saturation=5'])):
                scenario.write_text(json.dumps({'second':True,**flags}))
                subprocess.run(['node',str(Path(__file__).parent/'replay777.js'),str(raw),str(scenario),str(root),str(output)],check=True)
                self.assertEqual([e['text'] for e in json.loads(output.read_text())['events'] if e['kind']=='sv'],expected)
                self.assertEqual([(e['type'],e['data']) for e in json.loads(output.read_text())['events'] if e['kind']=='block_entity'],[(4,'{"note":1}')])


if __name__=='__main__':unittest.main()
