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
    from compiler import Refusal, parse
finally:
    sys.path.pop(0)
    sys.dont_write_bytecode = _previous


def preview(source, name, sender, arguments):
    callbacks = parse(source)['callbacks']
    command = next((c for c in callbacks if c['event'] == 'onCommand'
                    and c['command'] == name), None)
    if command is None:
        raise ValueError(f'Команда «{name}» не зарегистрирована')

    fields = {'name': name, 'senderName': sender}
    actions = []
    for action in command['actions']:
        operation = action['operation']
        if operation not in {'log', 'broadcast', 'reply'}:
            raise ValueError(f'Предпросмотр не поддерживает действие «{operation}»')
        parts = []
        for kind, value in action['expression']:
            if kind == 'literal':
                parts.append(value)
            elif kind == 'argument':
                parts.append(arguments[value] if value < len(arguments) else '')
            elif kind == 'command' and value in fields:
                parts.append(fields[value])
            else:
                raise ValueError('Неизвестное поле команды')
        text = ''.join(parts)
        # Размер буфера в generate() переводчика без завершающего байта.
        if len(text.encode('utf-8')) > 131072:
            raise ValueError('Текст действия превышает 128 КиБ')
        actions.append({'operation': operation, 'text': text})
    return {'command': name, 'requiredLevel': command['level'], 'actions': actions}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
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
        result = preview(raw.decode('utf-8'), args.name, args.sender, args.arguments)
    except Refusal as error:
        issue = error.issue
        parser.error(f"{args.source}:{issue['line']}:{issue['column']}: {issue['code']}: {error}")
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print(json.dumps(result, ensure_ascii=False, indent=2))


if __name__ == '__main__':
    main()
