"""Предпросмотр команды ModAPI 26.3 без запуска Java и сервера."""
import argparse
import json
from pathlib import Path
import sys

# Используем тот же разбор, что и при переводе. Исходник читается как данные.
_previous = sys.dont_write_bytecode
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'mod-translator'))
try:
    sys.dont_write_bytecode = True
    from compiler import ACTION_TEXT_BYTES, Refusal, parse
finally:
    sys.path.pop(0)
    sys.dont_write_bytecode = _previous


def preview(source, name, sender, arguments, level=None):
    callbacks = parse(source)['callbacks']
    command = next((c for c in callbacks if c['event'] == 'onCommand'
                    and c['command'] == name), None)
    if command is None:
        raise ValueError(f'Команда «{name}» не зарегистрирована')
    if level is not None:
        if type(level) is not int or not 0 <= level <= 4:
            raise ValueError('Уровень прав отправителя — целое число от 0 до 4')
        if level < command['level']:
            raise ValueError(f"Недостаточно прав для /{name}: нужен уровень {command['level']}, указан {level}")

    fields = {'name': name, 'senderName': sender}
    actions = []
    for action in command['actions']:
        operation = action['operation']
        if operation not in {'log', 'broadcast', 'reply'}:
            raise ValueError(f'Предпросмотр не поддерживает действие «{operation}»')
        parts = []
        used = 0
        for kind, value in action['expression']:
            if kind == 'literal':
                parts.append(value)
            elif kind == 'argument':
                parts.append(arguments[value] if value < len(arguments) else '')
            elif kind == 'command' and value in fields:
                parts.append(fields[value])
            else:
                raise ValueError('Неизвестное поле команды')
            # Как append в generate(): проверяем каждую часть до склейки.
            used += len(parts[-1].encode('utf-8'))
            if used > ACTION_TEXT_BYTES:
                raise ValueError('Текст действия превышает 128 КиБ')
        actions.append({'operation': operation, 'text': ''.join(parts)})
    return {'command': name, 'requiredLevel': command['level'], 'actions': actions}


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument('--level', type=int, choices=range(5), help='уровень прав отправителя')
    parser.add_argument('source', type=Path, help='исходник ModAPI в UTF-8')
    parser.add_argument('name', help='имя команды без /')
    parser.add_argument('sender', help='имя отправителя')
    parser.add_argument('arguments', nargs='*', help='готовые аргументы команды')
    args = parser.parse_args()
    try:
        with args.source.open('rb') as stream:
            raw = stream.read(65537)
        if len(raw) > 65536:
            raise Refusal('source-size', 'Исходник больше 64 КиБ')
        result = preview(raw.decode('utf-8'), args.name, args.sender, args.arguments, args.level)
    except Refusal as error:
        issue = error.issue
        parser.error(f"{args.source}:{issue['line']}:{issue['column']}: {issue['code']}: {error}")
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print(json.dumps(result, ensure_ascii=False, indent=2))


if __name__ == '__main__':
    main()
