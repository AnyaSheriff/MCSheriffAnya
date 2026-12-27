"""Предпросмотр команды, чата, входа или выхода игрока ModAPI 26.3 без запуска сервера."""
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
    actions = render_actions(command, fields, arguments)
    return {'command': name, 'requiredLevel': command['level'], 'actions': actions}


def event_actions(source, event, fields):
    actions = []
    for callback in parse(source)['callbacks']:
        if callback['event'] == event:
            actions.extend(render_actions(callback, fields))
    return actions


def preview_chat(source, player, uuid, message):
    # Как в generate(): cancel выставляет общий флаг, обход продолжается.
    actions = event_actions(source, 'onChat', {'playerName': player, 'playerUuid': uuid, 'message': message})
    return {'event': 'onChat', 'cancelled': any(a['operation'] == 'cancel' for a in actions),
            'actions': actions}


def render_actions(callback, fields, arguments=()):
    field_kind = {'onChat': 'chat', 'onCommand': 'command', 'onJoin': 'player', 'onQuit': 'player'}[callback['event']]
    actions = []
    for action in callback['actions']:
        operation = action['operation']
        if field_kind == 'chat' and operation == 'cancel':
            actions.append({'operation': 'cancel'})
            continue
        if operation not in {'log', 'broadcast'} and operation != {'command': 'reply', 'player': 'message'}.get(field_kind):
            raise ValueError(f'Предпросмотр не поддерживает действие «{operation}»')
        parts = []
        used = 0
        for kind, value in action['expression']:
            if kind == 'literal':
                parts.append(value)
            elif kind == 'argument' and field_kind == 'command':
                parts.append(arguments[value] if value < len(arguments) else '')
            elif kind == field_kind and value in fields:
                parts.append(fields[value])
            else:
                raise ValueError('Неизвестное поле события')
            # Как append в generate(): проверяем каждую часть до склейки.
            used += len(parts[-1].encode('utf-8'))
            if used > ACTION_TEXT_BYTES:
                raise ValueError('Текст действия превышает 128 КиБ')
        action_out = {'operation': operation, 'text': ''.join(parts)}
        if operation == 'message':
            action_out['recipient'] = fields['uuid']
        actions.append(action_out)
    return actions


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--level', type=int, choices=range(5), help='уровень прав отправителя')
    mode.add_argument('--chat', action='store_true', help='после файла: имя игрока, UUID и сообщение')
    mode.add_argument('--join', dest='event', action='store_const', const='onJoin', help='вход: имя игрока и UUID')
    mode.add_argument('--quit', dest='event', action='store_const', const='onQuit', help='выход: имя игрока и UUID')
    parser.add_argument('source', type=Path, help='исходник ModAPI в UTF-8')
    parser.add_argument('name', help='имя команды без / или имя игрока в чате')
    parser.add_argument('sender', help='имя отправителя команды или UUID игрока в чате')
    parser.add_argument('arguments', nargs='*', help='готовые аргументы команды или одно сообщение')
    args = parser.parse_args()
    if args.event and args.arguments:
        parser.error('Для входа и выхода нужны только имя игрока и UUID после файла')
    if args.chat and len(args.arguments) != 1:
        parser.error('Для --chat передайте сообщение одним аргументом')
    try:
        with args.source.open('rb') as stream:
            raw = stream.read(65537)
        if len(raw) > 65536:
            raise Refusal('source-size', 'Исходник больше 64 КиБ')
        source = raw.decode('utf-8')
        if args.event:
            result = {'event': args.event, 'actions': event_actions(source, args.event, {'name': args.name, 'uuid': args.sender})}
        elif args.chat:
            result = preview_chat(source, args.name, args.sender, args.arguments[0])
        else:
            result = preview(source, args.name, args.sender, args.arguments, args.level)
    except Refusal as error:
        issue = error.issue
        parser.error(f"{args.source}:{issue['line']}:{issue['column']}: {issue['code']}: {error}")
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print(json.dumps(result, ensure_ascii=False, indent=2))


if __name__ == '__main__':
    main()
