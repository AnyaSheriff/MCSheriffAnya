"""Поворот при входе и возрождении. Наблюдения на Java 26.3 и 1.21.11."""

import io
import math
import struct

from probe_block_entities import nbt
from probe_gameplay import packed, string
from smoke import varint


WORLD = (65.5, -14.25)
PERSONAL = (-71.25, 31.5)
ZERO = (0., 0.)


def check_death(rows, victim, entity, observer):
    """Проверяем порядок на каждом соединении отдельно."""
    events = [r for r in rows if r['name'] in ('death_combat_event', 'system_chat', 'respawn')]
    own = [r for r in events if r['peer'] == victim]
    other = [r for r in events if r['peer'] == observer]
    if (len(events) != 4 or [r['name'] for r in own] != ['death_combat_event', 'system_chat', 'respawn']
            or [r['name'] for r in other] != ['system_chat']):
        raise ValueError(f'{victim}: неверный порядок или число сообщений о смерти')
    packet = bytes.fromhex(own[0]['hex'])
    prefix = varint(entity)
    if not packet.startswith(prefix):
        raise ValueError(f'{victim}: смерть другой сущности')
    body = packet[len(prefix):]
    data = io.BytesIO(body)
    try:
        message = nbt(data)
    except (AssertionError, IndexError, struct.error, ValueError) as err:
        raise ValueError(f'{victim}: повреждён текст смерти') from err
    args = message.get('with') if isinstance(message, dict) else None
    if (data.read() or not isinstance(args, list) or len(args) != 1
            or not isinstance(args[0], dict) or args[0].get('text') != victim
            or message.get('translate') != 'death.attack.genericKill'):
        raise ValueError(f'{victim}: неверное имя или причина смерти')
    if any(bytes.fromhex(r['hex']) != body + b'\0' for r in (own[1], other[0])):
        raise ValueError(f'{victim}: текст в чате отличается от экрана смерти или показан над инвентарём')


def check_return(records, advertised, stage, index):
    """Проверяем первый телепорт после Respawn и оба объявления общей точки."""
    names = [row['name'] for row in records]
    if names.count('respawn') != 1 or names.count('position') != 1 or names.index('respawn') >= names.index('position'):
        raise ValueError(f'{stage}: нарушен порядок возрождения')
    position = records[names.index('position')]['position']
    expected = {'default': ZERO, 'world': WORLD, 'personal': PERSONAL, 'personal-default': ZERO}[stage]
    if len(position) != 5 or not all(map(math.isfinite, position)) or tuple(position[-2:]) != expected:
        raise ValueError(f'{stage}: получено {position}, ожидались углы {expected}')
    if stage.startswith('personal') and tuple(position[:3]) != (index + 1.5, 100.1, 2.5):
        raise ValueError(f'{stage}: другая личная точка {position}')
    if len(advertised) != 2:
        raise ValueError(f'{stage}: объявлений общей точки {len(advertised)}')
    prefix = string('minecraft:overworld')
    for packet in advertised:
        if len(packet) != len(prefix) + 16 or not packet.startswith(prefix):
            raise ValueError(f'{stage}: неверный пакет общей точки')
        if stage != 'default' and packet[len(prefix):-8] != packed(0, 100, 0):
            raise ValueError(f'{stage}: изменилась общая точка')
        if struct.unpack('>ff', packet[-8:]) != (ZERO if stage == 'default' else WORLD):
            raise ValueError(f'{stage}: вместо углов общей точки получены другие углы')
    return position


def run_respawn(session):
    for client in session.clients:
        initial = next(row for row in client.records if row['name'] == 'position')
        if tuple(initial['position'][-2:]) != ZERO:
            raise ValueError(f'{client.name}: неверные углы первого входа')
    session.command('fill -10 99 -10 10 99 10 stone', 'fill -10 100 -10 10 103 10 air')
    session.check_chat()
    for stage in ('default', 'world', 'personal', 'personal-default'):
        session.phase('respawn-' + stage)
        if stage == 'world':
            session.command('setworldspawn 0 100 0 65.5 -14.25')
            session.check_chat()
        for index, client in enumerate(session.clients):
            if stage.startswith('personal'):
                suffix = ' -71.25 31.5' if stage == 'personal' else ''
                session.command(f'spawnpoint {client.name} {index+1} 100 2{suffix}')
            yaw, pitch = ((152.75, 35.25), (-80.5, -25.5))[index]
            before = len(client.records)
            session.command(f'gamemode survival {client.name}', f'tp {client.name} 1.5 100 1.5 {yaw} {pitch}')
            session.pump(6, lambda: any(r['name'] == 'position' and r['position'][-2:] == [yaw, pitch]
                                        for r in client.records[before:]))
            session.pump(.35)
            first_death = len(client.rows)
            session.command(f'kill {client.name}')
            session.pump(6, lambda: client.health is not None and client.health <= 0)
            start, first = len(client.records), len(client.rows)
            client.send('client_command', b'\0')
            session.pump(12, lambda: client.health > 0 and any(
                row['name'] == 'position' for row in client.records[start:]))
            session.check_chat()
            session.pump(.25)
            check_death(client.rows[first_death:], client.name, client.id, session.clients[1-index].name)
            advertised = [bytes.fromhex(r['hex']) for r in client.rows[first:]
                          if r['peer'] == client.name and r['name'] == 'spawn_position']
            position = check_return(client.records[start:], advertised, stage, index)
            session.report.setdefault('respawns', []).append(dict(
                stage=stage, version=client.version, peer=client.name, death_entity=client.id,
                before=[yaw, pitch], after=position))
