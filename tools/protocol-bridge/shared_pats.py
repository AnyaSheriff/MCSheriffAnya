"""PatPat v2. Три клиента 1.21.11 и один обычный клиент 26.3 в одном мире."""

from probe_gameplay import string
from smoke import varint


REGISTER = 'minecraft:register'
UNREGISTER = 'minecraft:unregister'
HELLO = 'patpat:hello_patpat_player_s2c_packet'
ACK = 'patpat:hello_patpat_server_c2s_packet'
REQUEST = 'patpat:pat_entity_c2s_packet_v2'
EVENT = 'patpat:pat_entity_s2c_packet_v2'
VERSION = bytes([1, 3, 1])


def pat_frame(payload):
    for channel in (HELLO, EVENT, REGISTER, UNREGISTER):
        prefix = string(channel)
        if not payload.startswith(prefix):
            continue
        data = payload[len(prefix):]
        if channel in (REGISTER, UNREGISTER):
            names = data.split(b'\0')
            if not any(n.startswith(b'patpat:') for n in names):
                return None
            if sorted(names) != sorted([ACK.encode(), REQUEST.encode()]):
                raise ValueError(f'неверный набор каналов PatPat {names[:6]}')
        return channel, data
    return None


def run_pats(session, join):
    actor = next(p for p in session.clients if p.version == 774)
    native = next(p for p in session.clients if p.version == 777)
    witness = join('MiaWitness', 774)
    nearby = join('Dan', 774)
    session.phase('pat')
    session.command(f'tp {actor.name} 0.5 100 0.5 0 0', f'tp {witness.name} 0.5 100 2.5 0 0',
                    f'tp {nearby.name} 2.5 100 2.5 0 0', f'tp {native.name} 2.5 100 0.5 0 0')
    session.check_chat()
    session.pump(.4)
    rows = session.report['rows']
    start = 0

    def send(peer, channel, data):
        peer.send('custom_payload', string(channel) + data)

    def frames():
        return [(r['peer'], r['pat_channel'], bytes.fromhex(r['hex']))
                for r in rows[start:] if 'pat_channel' in r]

    def check(expected):
        nonlocal start
        session.pump(.45)
        have = frames()
        if sorted(have) != sorted(expected):
            raise ValueError(f'PatPat получено {have[:10]}, ожидалось {expected[:10]}')
        start = len(rows)

    def pat(sender, target, recipients):
        send(sender, REQUEST, varint(target))
        check([(c.name, EVENT, varint(target) + varint(c.id)) for c in recipients])

    channels = b'\0'.join([ACK.encode(), REQUEST.encode()])
    for peer in session.clients:
        send(peer, REGISTER, HELLO.encode())
        send(peer, ACK, VERSION)
    check([])
    for peer in session.clients:
        send(peer, REGISTER, EVENT.encode())
    check([(p.name, ch, body) for p in (actor, witness, nearby)
           for ch, body in [(REGISTER, channels), (HELLO, VERSION)]])
    send(actor, ACK, b'\1\3\0')
    send(witness, ACK, VERSION)
    pat(actor, witness.id, [])
    send(actor, ACK, VERSION)
    pat(actor, witness.id, [witness])
    send(nearby, ACK, VERSION)
    send(native, ACK, VERSION)
    pat(native, witness.id, [])
    pat(actor, witness.id, [witness, nearby])
    pat(witness, actor.id, [actor, nearby])
    pat(actor, native.id, [witness, nearby])
    # Сервер показывает по три чанка. Цель остаётся в чанке (0, 0),
    # отправитель стоит в (1, 0). Высота получателя не меняет результат.
    session.command(f'tp {actor.name} 16.25 100 1.5 0 0', f'tp {witness.name} 15.25 100 1.5 0 0')
    for x, visible in [(63.9, True), (64.25, False), (-47.99, True), (-48.1, False)]:
        session.command(f'tp {nearby.name} {x} 166 1.5 0 0')
        session.pump(4, lambda: abs(nearby.position[0] - x) < .001)
        session.check_chat()
        pat(actor, witness.id, [witness, nearby] if visible else [witness])
    session.command(f'tp {actor.name} 0.5 100 0.5 0 0', f'tp {witness.name} 0.5 100 2.5 0 0',
                    f'tp {nearby.name} 2.5 100 2.5 0 0')
    session.check_chat()
    for data in (varint(actor.id), varint(2**30), varint(witness.id) + b'\0', b'\x80'):
        send(actor, REQUEST, data)
        check([])
    session.command(f'item replace entity {actor.name} weapon.mainhand with stone')
    session.check_chat()
    pat(actor, witness.id, [])
    session.command(f'clear {actor.name}', f'tp {witness.name} 9.5 100 2.5 0 0')
    session.check_chat()
    pat(actor, witness.id, [])
    session.command(f'tp {witness.name} 0.5 100 2.5 0 0')
    session.check_chat()
    offset = len(actor.records)
    session.command('summon minecraft:cow 0.5 100 3.5 {NoAI:1b,Silent:1b,PersistenceRequired:1b}')
    session.pump(3, lambda: any(r['name'] == 'spawn_entity' for r in actor.records[offset:]))
    cow = next(r['entity'] for r in actor.records[offset:] if r['name'] == 'spawn_entity')
    session.pump(.3)
    send(actor, REQUEST, varint(cow))
    send(actor, REQUEST, varint(witness.id))
    check([(p.name, EVENT, varint(cow) + varint(p.id)) for p in (witness, nearby)])
    send(nearby, UNREGISTER, EVENT.encode())
    check([(nearby.name, UNREGISTER, channels)])
    pat(actor, witness.id, [witness])
    pat(nearby, actor.id, [])
    session.check_chat()
