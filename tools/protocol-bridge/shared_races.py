"""Меню учебного модуля на 774, второй игрок на 777. Без внешнего мода."""
import hashlib
import io
import json
import shutil

from probe_gameplay import string
from smoke import read_varint


STATE = 'fourlegacy:state_v1'
SELECT = 'fourlegacy:select_v1'
REGISTER = 'minecraft:register'
UNREGISTER = 'minecraft:unregister'


def install_demo(root, work):
    examples = root / 'plugins-examples'
    wasm = examples / 'target/wasm32-wasip2/release/race_demo.wasm'
    if not wasm.is_file():
        raise ValueError('сначала соберите plugins-examples для wasm32-wasip2')
    dst = work / 'modules/race-demo'
    dst.mkdir(parents=True)
    shutil.copyfile(examples / 'race-demo/plugin.toml', dst / 'plugin.toml')
    shutil.copyfile(wasm, dst / wasm.name)
    return hashlib.sha256((dst / wasm.name).read_bytes()).hexdigest()


def race_frame(payload):
    for channel in (REGISTER, UNREGISTER, STATE):
        prefix = string(channel)
        if not payload.startswith(prefix):
            continue
        data = payload[len(prefix):]
        if channel != STATE:
            if SELECT.encode() not in data.split(b'\0'):
                return None
            if data != SELECT.encode():
                raise ValueError('объявлен лишний канал модуля')
            return channel, None
        buf = io.BytesIO(data)
        size = read_varint(buf.read)
        body = buf.read()
        if len(body) != size or size > 32767:
            raise ValueError('неверная длина меню')
        return channel, json.loads(body.decode())
    return None


def run_races(session, enabled, reconnect):
    actor = next(p for p in session.clients if p.version == 774)
    other = next(p for p in session.clients if p.version == 777)
    rows = session.report['rows']
    first = len(rows)

    def frames():
        return [(r['peer'], r['race_channel']) for r in rows if 'race_channel' in r]

    def expect(*channels):
        session.pump(.22)
        if frames() != [(actor.name, ch) for ch in channels]:
            raise ValueError(f'неожиданный обмен меню {frames()[:12]}')

    def latest():
        return next(r['menu'] for r in reversed(rows) if r.get('race_channel') == STATE)

    def select_open(name):
        state = latest()
        if not state['open']:
            raise ValueError('меню для выбора закрыто')
        race, = [r for r in state['races'] if r['name'] == name and r['clan'] == 'coast']
        return string(SELECT) + string(race['clan']) + string(race['id'])

    subscribe = string(REGISTER) + STATE.encode()
    choose = string(SELECT) + string('coast') + string('pilot')
    actor.send('custom_payload', choose)
    other.send('custom_payload', subscribe)
    expect()
    actor.send('custom_payload', subscribe + b'\0appleskin:saturation')
    session.pump(4, lambda: any(r.get('channel') == 'appleskin:saturation'
                               and r['peer'] == actor.name for r in rows[first:]))
    if not enabled:
        actor.send('custom_payload', choose)
        expect()
        session.check_chat()
        return
    session.pump(3, lambda: len(frames()) >= 2)
    expect(REGISTER, STATE)
    state = latest()
    offered = [(r['clan'], r['id']) for r in state['races']]
    if not state['open'] or 'profile' in state or offered != [('coast', 'keeper'), ('coast', 'pilot')]:
        raise ValueError(f'неверный список перед выбором {offered}')
    actor.send('custom_payload', subscribe)
    other.send('custom_payload', choose)
    for invalid in [choose + b'\0', string(SELECT) + string('coast') + string('unknown'),
                    string(SELECT) + string('other') + string('pilot'), choose[:-1]]:
        actor.send('custom_payload', invalid)
    expect(REGISTER, STATE)
    actor.send('custom_payload', string(UNREGISTER) + STATE.encode())
    actor.send('custom_payload', choose)
    session.pump(3, lambda: len(frames()) >= 3)
    expect(REGISTER, STATE, UNREGISTER)
    actor.send('custom_payload', subscribe)
    session.pump(3, lambda: len(frames()) >= 5)
    if not latest()['open']:
        raise ValueError('выбор принят после отписки')
    # Повторный клик от предыдущего окна даже с теми же расами не принимается.
    actor.send('custom_payload', choose)
    expect(REGISTER, STATE, UNREGISTER, REGISTER, STATE)
    actor.send('custom_payload', select_open('Лоцман'))
    actor.send('custom_payload', select_open('Смотритель'))
    session.pump(4, lambda: len(frames()) >= 7)
    selected = REGISTER, STATE, UNREGISTER, REGISTER, STATE, STATE, UNREGISTER
    expect(*selected)
    profile = latest()['profile']
    if latest()['open'] or (profile['name'], profile['clan'], profile['race']) != (actor.name, 'coast', 'pilot'):
        raise ValueError('отсутствует правильное подтверждение выбора')
    session.clients.remove(actor)
    actor.sock.close()
    session.pump(.75)
    actor = reconnect(actor.name, actor.version)
    session.phase('race-demo')
    expect(*selected)
    actor.send('custom_payload', subscribe)
    session.pump(4, lambda: len(frames()) >= 8)
    expect(*selected, STATE)
    if latest()['open'] or latest()['profile'] != profile:
        raise ValueError('выбор игрока не сохранился после нового входа')
    session.command('plugman unload race-demo')
    session.check_chat()
    session.command('plugman load race-demo')
    session.pump(8, lambda: len(frames()) >= 9)
    expect(*selected, STATE, STATE)
    if latest()['open'] or latest()['profile'] != profile:
        raise ValueError('после загрузки модуля профиль не восстановился')
    # Открытый выбор второго игрока должен обновиться без переподключения.
    session.clients.remove(actor)
    actor.sock.close()
    session.pump(.7)
    offset = len(frames())
    actor = reconnect('TestGuest2', 774)
    session.phase('race-demo')
    actor.send('custom_payload', subscribe)
    session.pump(4, lambda: len(frames()) >= offset + 2)
    if not latest()['open']:
        raise ValueError('новый игрок получил чужую расу')
    old = select_open('Смотритель')
    session.command('plugman reload race-demo')
    session.pump(8, lambda: len(frames()) >= offset + 5)
    channels = [ch for player, ch in frames()[offset:] if player == actor.name]
    if channels != [REGISTER, STATE, UNREGISTER, REGISTER, STATE] or not latest()['open']:
        raise ValueError(f'не обновилось открытое меню {channels}')
    actor.send('custom_payload', old)
    session.pump(.75)
    if len(frames()) != offset + 5 or not latest()['open']:
        raise ValueError('запоздалый выбор попал в новое окно после перезагрузки')
    actor.send('custom_payload', select_open('Лоцман'))
    session.pump(4, lambda: len(frames()) >= offset + 7)
    if latest()['open'] or latest()['profile']['race'] != 'pilot':
        raise ValueError('после перезагрузки модуля выбор недоступен')
    session.check_chat()
