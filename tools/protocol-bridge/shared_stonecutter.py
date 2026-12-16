"""Выбор рецепта и передача результата второму игроку через обычный сундук."""

import io
import struct

from probe_stonecutter_776 import plain_template, skip_string, uint
from smoke import read_varint, varint


# Только участвующие в проверке предметы из закреплённых items.json.
# В 1.21.11 новые минералы видны как камень, новые плиты как кварцевые.
# В каждой паре указаны видимые ID версии 1.21.11 и 26.3 соответственно.
STONE = (1, 1)
CASES = (
    # Вход, видимый номер входа, номер кнопки, результат, выход за один блок.
    ('stone', STONE, 0, (378, 452), 1),
    ('sulfur', (1, 26), 0, (1, 39), 1),
    ('cinnabar', (1, 40), 1, (293, 49), 2),
    ('potent_sulfur', (1, 27), None, None, 0),
    ('white_concrete', (614, 689), 0, (293, 721), 2),
    ('stone', STONE, 2, (288, 360), 2),
    ('deepslate', (8, 8), 16, (475, 550), 1),
    ('purpur_block', (326, 399), 0, (327, 400), 1),
    ('purpur_pillar', (327, 400), None, None, 0),
    ('tuff', (12, 12), 0, (25, 25), 1),
    ('blackstone', (1385, 1537), 4, (1394, 1546), 2),
)


def _check(condition, detail):
    if not condition:
        raise ValueError(detail)


def item(ids, version):
    return ids[{774: 0, 777: 1}[version]]


def visible_recipes(payload, version):
    """Разобрать только интересующие нас входы, не записывать таблицу в отчёт."""
    data = io.BytesIO(payload)
    chosen = {item(case[1], version): [] for case in CASES}
    for _ in range(uint(data, 4096)):
        skip_string(data)
        for _ in range(uint(data)):
            uint(data)
    for _ in range(uint(data)):
        size = uint(data, 65537)
        _check(size, 'неожиданный тег вместо списка входов')
        inputs = {uint(data) for _ in range(size - 1)}
        display = uint(data, 10)
        if display == (2 if version == 774 else 4):
            output, count = uint(data), 1
        elif display == 5 and version == 777:
            template = plain_template(data)
            output, count = template['item'], template['count']
        elif display == 3 and version == 774:
            count, output = uint(data, 64), uint(data)
            _check(count and output and uint(data) == uint(data) == 0, 'сложная стопка в списке')
        else:
            raise ValueError(f'неподдерживаемая форма показа {display}')
        for source in inputs.intersection(chosen):
            chosen[source].append((output, count))
    _check(not data.read(), 'лишние данные в списке камнереза')
    return chosen


def _stack(data):
    count = uint(data, 64)
    if not count:
        return None
    result = uint(data), count
    _check(uint(data) == uint(data) == 0, 'предмет с компонентами в простом меню')
    return result


def menu(rows, peer, size):
    """Собрать последнее состояние окна с учётом полных и частичных обновлений."""
    slots = {}
    for row in rows:
        if row['peer'] != peer.name or row['name'] not in ('window_items', 'set_slot'):
            continue
        data = io.BytesIO(bytes.fromhex(row['hex']))
        if read_varint(data.read) != peer.window:
            continue
        read_varint(data.read)
        if row['name'] == 'window_items':
            _check(uint(data) == size, 'неверный размер меню')
            slots = {i: _stack(data) for i in range(size)}
            _stack(data)  # при двух обычных щелчках предмет временно на курсоре
        else:
            slot, = struct.unpack('>h', data.read(2))
            slots[slot] = _stack(data)
        _check(not data.read(), 'лишние данные в обновлении меню')
    _check(len(slots) == size, f'неполный снимок меню {peer.name}')
    return {i: stack for i, stack in slots.items() if stack}


def run_stonecutter(session):
    actor, observer = session.clients
    session.command(*(f'gamemode survival {p.name}' for p in session.clients),
                    f'tp {actor.name} 0.5 100 0.5 0 25', f'tp {observer.name} 2.5 100 0.5 0 25',
                    f'clear {observer.name}', 'fill -1 100 1 1 105 4 air',
                    'kill @e[type=minecraft:item]', 'setblock 0 100 2 stonecutter')
    session.check_chat()
    session.pump(.4)
    rows = session.report['rows']
    checks = session.report['stonecutter'] = []
    initial = actor.recipes
    peer_initial = observer.recipe_updates
    old_world = actor.version == 774 and session.report['original']
    _check(initial and len(initial[1]) == (7 if old_world else 11), 'неверное число рецептов камня')

    def open_menu(peer, position):
        begin = len(rows)
        peer.use(position)
        session.pump(3, lambda: peer.window is not None)
        session.pump(.2)
        return begin

    for material, source, button, output, count in (CASES[:1] if old_world else CASES):
        session.phase('cut-' + material)
        session.command(f'clear {actor.name}', 'setblock 1 100 2 air', 'setblock 1 100 2 chest',
                        f'item replace entity {actor.name} hotbar.0 with {material} 2')
        session.check_chat()
        session.pump(.45)
        begin = open_menu(actor, (0, 100, 2))
        source_id = item(source, actor.version)
        session.pump(2, lambda: menu(rows[begin:], actor, 38).get(29) == (source_id, 2))
        if button is None:
            actor.click(29)
            session.pump(.2)
            actor.click(0)
        else:
            actor.click(29, 1)
        session.pump(.45)
        content = menu(rows[begin:], actor, 38)
        _check(content == {0: (source_id, 2)}, (material, 'вход', content))
        options = actor.recipes[source_id]
        check = dict(material=material, buttons=len(options), button=button)
        if button is None:
            _check(not options, (material, options))
            actor.close_menu()
            session.pump(.3)
            _check(actor.recipes == initial, 'после закрытия не вернулись рецепты камня')
            checks.append(check)
            continue
        visible = item(output, actor.version)
        _check(options[button] == (visible, count), (material, 'кнопка', options))
        actor.send('enchant_item', varint(actor.window) + varint(button))
        session.pump(.3)
        content = menu(rows[begin:], actor, 38)
        _check(content == {0: (source_id, 2), 1: (visible, count)}, (material, 'выбор', content))
        actor.click(1, 1)
        session.pump(.35)
        content = menu(rows[begin:], actor, 38)
        _check(content == {37: (visible, 2 * count)}, (material, 'результат', content))
        _check(actor.recipes == initial, 'после расхода не вернулись рецепты камня')
        actor.close_menu()
        session.pump(.15)
        start = open_menu(actor, (1, 100, 2))
        actor.click(62, 1)
        session.pump(.3)
        content = menu(rows[start:], actor, 63)
        _check(content == {0: (visible, 2 * count)}, (material, 'передача', content))
        actor.close_menu()
        session.pump(.15)
        start = open_menu(observer, (1, 100, 2))
        content = menu(rows[start:], observer, 63)
        _check(content == {0: (item(output, observer.version), 2 * count)}, (material, 'сундук', content))
        observer.close_menu()
        session.pump(.2)
        check.update(actor_item=visible, observer_item=content[0][0], transferred=2 * count)
        checks.append(check)
    _check(observer.recipe_updates == peer_initial, 'у другого игрока изменилась таблица рецептов')
    session.check_chat()
