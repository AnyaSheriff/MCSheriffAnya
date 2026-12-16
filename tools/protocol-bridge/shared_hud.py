"""Проверка необязательных каналов AppleSkin без установки модов в тестовом клиенте."""

import io
import math
import struct

from probe_gameplay import string
from smoke import read_varint


SAT = 'appleskin:saturation'
EXH = 'appleskin:exhaustion'
REGEN = 'appleskin:natural_regeneration'


def hud_update(payload):
    data = io.BytesIO(payload)
    channel = data.read(read_varint(data.read)).decode('utf-8')
    raw = data.read()
    if channel in (SAT, EXH):
        if len(raw) != 4 or not 0 <= struct.unpack('>f', raw)[0] < math.inf:
            raise ValueError(f'неверный уровень {channel}')
    elif channel == REGEN:
        if raw not in (b'\0', b'\1'):
            raise ValueError('неверный флаг естественного восстановления')
    else:
        return None
    return channel, raw


def subscribe_early(peer):
    # Клиент Fabric 1.21.11 отправил список до первого подтверждения телепорта.
    peer.send('custom_payload', string('minecraft:register') +
              '\0'.join(['fabric:recipe_sync', SAT, EXH, REGEN]).encode('ascii'))


def early_hud(session):
    actor = next(p for p in session.clients if p.version == 774)
    session.pump(.4)
    rows = session.report['rows']
    updates = [(r['peer'], r['channel'], r['hex']) for r in rows if r.get('channel')]
    if updates != [(actor.name, SAT, '40a00000'), (actor.name, EXH, '00000000')]:
        raise ValueError(f'неверные данные при входе {updates[:10]}')


def run_hud(session):
    actor = next(p for p in session.clients if p.version == 774)
    other = next(p for p in session.clients if p.version == 777)
    rows = session.report['rows']
    first = len(rows)

    def updates():
        return [(r['peer'], r['channel'], r['hex']) for r in rows[first:] if r.get('channel')]

    def listen(peer, add, names):
        channel = 'minecraft:register' if add else 'minecraft:unregister'
        peer.send('custom_payload', string(channel) + '\0'.join(names).encode('ascii'))

    session.command(f'gamemode survival {actor.name}', 'gamerule minecraft:natural_health_regeneration false')
    session.check_chat()
    session.pump(.4)
    if updates():
        raise ValueError('данные отправлены без подписки')
    listen(other, True, [SAT, EXH, REGEN])
    listen(actor, True, ['fabric:recipe_sync', REGEN, SAT, EXH])
    session.pump(3, lambda: len(updates()) >= 3)
    snapshot = updates()
    if [(n, ch) for n, ch, _ in snapshot] != [(actor.name, ch) for ch in [REGEN, SAT, EXH]]:
        raise ValueError(f'неверная начальная подписка {snapshot}')
    if snapshot[0][2] != '00':
        raise ValueError('неверное начальное правило')
    listen(actor, True, [SAT, EXH])
    session.pump(.25)
    if updates() != snapshot:
        raise ValueError('повтор подписки повторил начальные данные')
    listen(actor, False, [SAT, EXH])
    session.pump(.25)
    session.command('gamerule minecraft:natural_health_regeneration true',
                    f'effect give {actor.name} minecraft:hunger 1 4 true')
    session.pump(1.5)
    if updates() != snapshot + [(actor.name, REGEN, '01')]:
        raise ValueError(f'ошибка частичной отписки {updates()[:8]}')
    listen(actor, True, [EXH])
    session.pump(2, lambda: len(updates()) >= 5)
    latest = updates()
    if (len(latest) != 5 or latest[-1][:2] != (actor.name, EXH)
            or latest[-1][2] == snapshot[-1][2]):
        raise ValueError(f'после новой подписки не пришло текущее истощение {latest[:8]}')
    listen(actor, False, [EXH, REGEN])
    session.pump(.25)
    session.command('gamerule minecraft:natural_health_regeneration false',
                    f'effect give {actor.name} minecraft:hunger 1 4 true')
    session.pump(1.4)
    session.command('gamerule minecraft:natural_health_regeneration true')
    session.check_chat()
    if updates() != latest:
        raise ValueError('после полной отписки получены изменения')
