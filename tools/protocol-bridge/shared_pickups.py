"""Сценарии подбора для probe_shared_survival.py."""

import struct

from probe_gameplay import packed
from smoke import varint


# ID из закреплённых таблиц Entity для 774 и 777.
ENTITY_TYPE = {
    774: {'arrow': 6, 'trident': 135, 'piglin': 101, 'item': 71},
    777: {'arrow': 6, 'trident': 139, 'piglin': 102, 'item': 72},
}


def _require(condition, evidence):
    if not condition:
        raise AssertionError(evidence)


def _spawns(peer, start, kind):
    wire_id = ENTITY_TYPE[peer.version][kind]
    return {
        row['entity']
        for row in peer.records[start:]
        if row['name'] == 'spawn_entity' and row['entity_type'] == wire_id
    }


def _collects(session, phase, row_start, records_start, kind, collector):
    """Ищет одну и ту же заранее показанную сущность у обоих клиентов."""
    pickups = {}
    for peer, start in zip(session.clients, records_start):
        item_ids = _spawns(peer, start, kind)
        collector_ids = {collector} if isinstance(collector, int) else _spawns(peer, start, collector)
        matches = [
            row for row in session.report['rows'][row_start:]
            if row['phase'] == phase and row['peer'] == peer.name and row['name'] == 'collect'
            and row['item'] in item_ids and row['by'] in collector_ids and row['count'] == 1
        ]
        if len(matches) != 1:
            return None
        pickups[peer.name] = (matches[0]['item'], matches[0]['by'])
    if len(set(pickups.values())) != 1:
        return None
    return next(iter(pickups.values()))


def _slot_updates(peer, start):
    return [
        row for row in peer.records[start:]
        if row['name'] in ('set_player_inventory', 'set_slot')
        and row.get('window', 0) in (0, -2)
    ]


def _projectile(session, phase, kind, row_start, records_start):
    actor, observer = session.clients
    weapon = 'bow' if kind == 'arrow' else 'trident'
    ammo = 3 if kind == 'arrow' else 1
    position = (0.5, 100, 0.5)
    actor.send('held_item_slot', struct.pack('>h', 0))
    session.command(
        'difficulty normal',
        f'gamemode survival {actor.name}',
        f'gamemode creative {observer.name}',
        f'clear {actor.name}',
        'fill -2 99 -2 4 99 4 stone',
        f'tp {actor.name} 0.5 100 0.5 0 90',
        f'tp {observer.name} 3.5 100 0.5 0 0',
        f'item replace entity {actor.name} hotbar.0 with minecraft:{weapon} 1',
    )
    if kind == 'arrow':
        session.command(f'item replace entity {actor.name} hotbar.1 with minecraft:arrow {ammo}')

    def armed():
        return (actor.position and tuple(actor.position[:3]) == position and actor.position[4] == 90
                and any(row['count'] == ammo for row in _slot_updates(actor, records_start[0])))

    session.pump(5, armed)
    session.check_chat()
    armed_update = next(row for row in reversed(_slot_updates(actor, records_start[0])) if row['count'] == ammo)
    recovered_item = armed_update['item']
    before_throw = len(actor.records)
    actor.sequence += 1
    actor.send('use_item', b'\0' + varint(actor.sequence) + struct.pack('>ff', 0., 90.))
    # Зарядка в выживании. Выстрел вниз оставляет снаряд под ногами стрелка.
    session.pump(1.25)
    # По actual777-use-action-observations.json действие 5 в 26.3
    # выбрасывает предмет. Отпускание кнопки в этой версии имеет номер 6.
    release = 6 if actor.version == 777 else 5
    actor.send('block_dig', varint(release) + packed(0, 0, 0) + b'\0' + varint(0))

    def collected():
        return _collects(session, phase, row_start, records_start, kind, actor.id)

    session.pump(8, collected)

    def returned():
        return any(row.get('item') == recovered_item and row['count'] == ammo
                   for row in _slot_updates(actor, before_throw))

    session.pump(5, returned)
    _require(returned(), f'{kind} не вернулся в инвентарь')
    return collected()


def _piglin(session, phase, row_start, records_start):
    actor, observer = session.clients
    # Узкий загон удерживает пиглина рядом со слитком. Оба наблюдателя
    # в творческом режиме, поэтому пиглин не отвлекается на бой.
    session.command(
        'difficulty normal',
        'gamerule minecraft:mob_griefing true',
        f'gamemode creative {actor.name}',
        f'gamemode creative {observer.name}',
        f'tp {actor.name} 0.5 100 0.5 0 0',
        f'tp {observer.name} 3.5 100 0.5 0 0',
        'fill -1 99 2 1 101 4 glass',
        'fill 0 100 3 0 101 3 air',
        'summon minecraft:piglin 0.5 100 3.5 {IsImmuneToZombification:1b}',
    )
    session.pump(5, lambda: all(_spawns(peer, start, 'piglin')
                                for peer, start in zip(session.clients, records_start)))
    session.command(
        'summon minecraft:item 0.5 100.15 3.5 {Item:{id:"minecraft:gold_ingot",count:1},PickupDelay:0s}',
    )

    def collected():
        return _collects(session, phase, row_start, records_start, 'item', 'piglin')

    session.pump(6, collected)
    result = collected()
    session.command('kill @e[type=minecraft:piglin]')
    return result


def run_pickup(session, name):
    """Выполняет стрелу, трезубец или подбор слитка и проверяет обоих клиентов."""
    if name not in ('arrow', 'trident', 'piglin'):
        raise ValueError(f'неизвестный сценарий подбора: {name}')
    session.phase(name)
    row_start = len(session.report['rows'])
    records_start = [len(peer.records) for peer in session.clients]
    if name == 'piglin':
        result = _piglin(session, name, row_start, records_start)
    else:
        result = _projectile(session, name, name, row_start, records_start)
        session.command(f'gamemode creative {session.clients[0].name}')
    _require(result is not None, f'нет одинакового подбора у обоих клиентов: {name}')
    session.check_chat()
    session.report.setdefault('pickups', {})[name] = dict(entity=result[0], collector=result[1])
