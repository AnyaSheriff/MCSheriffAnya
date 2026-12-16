"""Сравнение длительности эффектов на двух подключениях по пакетам 774 и 777."""
from smoke import varint


def effect_rows(rows, actor):
    return [(r['name'], r['hex']) for r in rows if r['peer'] == actor.name
            and r['name'] in ('entity_effect', 'remove_entity_effect')]


def run_effects(session):
    actor = session.clients[0]
    rows = session.report['rows']
    session.command('gamerule minecraft:natural_health_regeneration false',
                    f'gamemode survival {actor.name}')
    session.check_chat()

    def clear():
        session.command(f'effect clear {actor.name}')
        session.check_chat()
        session.pump(.12)

    def check(commands, expected):
        clear()
        start = len(rows)
        session.command(*commands)
        session.check_chat()
        if expected:
            session.pump(3, lambda: len(effect_rows(rows[start:], actor)) >= len(expected))
        session.pump(.15)
        actual = effect_rows(rows[start:], actor)
        if actual != expected:
            raise ValueError(f'{actor.version} {commands}: {actual}, ожидалось {expected}')

    for kind, number in [('saturation', 22), ('instant_health', 5), ('instant_damage', 6),
                         ('hunger', 16)]:
        key = varint(actor.id) + varint(number)
        give = f'effect give {actor.name} {kind}'
        def packet(ticks, level=0, flags=14):
            return 'entity_effect', (key + varint(level) + varint(ticks) + bytes([flags])).hex()

        # У остальных эффектов срок в секундах. Сравниваем и пропущенный аргумент.
        delay = 20 if kind == 'hunger' else 1
        for arg, duration in [('', 600 if delay == 20 else 1), ('1', delay), ('7', 7 * delay),
                              ('1000000', 1_000_000 * delay), ('infinite', -1)]:
            expected = [packet(duration)]
            if 0 < duration <= 7:
                expected.append(('remove_entity_effect', key.hex()))
            check([(give + ' ' + arg).rstrip()], expected)
            if kind == 'instant_damage':
                clear()
                session.command(f'effect give {actor.name} instant_health 1 4')
                session.pump(.23)
        if kind in ('saturation', 'instant_health'):
            check([give + ' 55', give + ' 7 1'], [packet(55), packet(7, 1, 6), packet(48, 0, 6)])
        check([give + ' 0', give + ' -1', give + ' 1000001'], [])
    clear()
    session.command('gamerule minecraft:natural_health_regeneration true',
                    f'gamemode creative {actor.name}')
    session.check_chat()
