"""Проверка имён ресурсов животных при входе без известных наборов."""
import hashlib
import io
import json
from pathlib import Path

from probe_block_entities import exact, nbt
from probe_gameplay import mapping
from smoke import read_varint


REFERENCE = json.loads((Path(__file__).parent / 'testdata/shared-appearances.json').read_text())
FIELDS = ('asset_id', 'baby_asset_id', 'model', 'assets', 'baby_assets')


def read_key(data):
    size = read_varint(data.read)
    if not 0 < size <= 256:
        raise ValueError('длина имени записи')
    return exact(data, size).decode().removeprefix('minecraft:')


def check_registry(payload, version):
    """Сверяем только внешний вид. Условия появления, порядок и лишние варианты могут отличаться."""
    data = io.BytesIO(payload)
    name = read_key(data)
    if name not in REFERENCE:
        return None
    ref = REFERENCE[name]
    count = read_varint(data.read)
    if not 1 <= count <= 128:
        raise ValueError(f'{name} — число вариантов {count}')
    observed = {}
    seen = set()
    for _ in range(count):
        key = read_key(data)
        if key in seen or exact(data, 1) != b'\x01':
            raise ValueError(f'{name}/{key} — повтор или нет описания')
        seen.add(key)
        fields = nbt(data)
        if not isinstance(fields, dict):
            raise ValueError(f'{name}/{key} — нет полей')
        if key in ref['names']:
            observed[key] = {k: fields[k] for k in FIELDS if k in fields}
    if data.read() or sorted(observed) != ref['names']:
        raise ValueError(f'{name} — не все варианты или лишние байты')
    encoded = json.dumps(observed, sort_keys=True, separators=(',', ':')).encode()
    if hashlib.sha256(encoded).hexdigest() != ref[str(version)]:
        raise ValueError(f'{name} — другие ресурсы для протокола {version}')
    return name, len(observed)


class Appearances:
    def __init__(self, schema, version):
        self.packet = mapping(schema, 'configuration', 'toClient')['registry_data']
        self.version = version
        self.checked = {}

    def observe(self, sock, packet, payload):
        if packet != self.packet:
            return False
        result = check_registry(payload, self.version)
        if result is not None:
            registry, count = result
            if registry in self.checked:
                raise ValueError(f'повторный реестр {registry}')
            self.checked[registry] = count
        return True

    def finish(self):
        missing = REFERENCE.keys() - self.checked.keys()
        if missing:
            raise ValueError(f'нет реестров внешности {sorted(missing)}')
        return dict(version=self.version, checked=self.checked)
