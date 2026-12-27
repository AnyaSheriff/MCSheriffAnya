import json
from pathlib import Path
import subprocess
import sys
import unittest

from preview_command import Refusal, preview, preview_chat


# Искусственный вход для проверки разбора, не исполняется.
SOURCE = '''import ru.mcsa.modapi.Context;
import ru.mcsa.modapi.Mod;
public final class Test implements Mod {
    public void initialize(Context ctx) {
        ctx.onStart(() -> { ctx.log("start"); });
        ctx.onCommand("other", 0, c -> {});
        ctx.onCommand("say", 2, c -> {
            ctx.log(c.senderName() + ":" + c.name());
            ctx.broadcast("Текст: " + c.argument(0));
            ctx.reply(c, c.argument(31));
        });
    }
}'''


class PreviewTests(unittest.TestCase):
    def test_chat_pass_and_limit(self):
        source = SOURCE.replace('ctx.onStart(() -> { ctx.log("start"); });',
                                'ctx.onChat(c -> { ctx.log(c.message() + c.message()); });')
        part = '🌲' * 16384
        self.assertEqual(preview_chat(source, 'A', 'id', part), {
            'event': 'onChat', 'cancelled': False,
            'actions': [{'operation': 'log', 'text': part * 2}]})
        with self.assertRaisesRegex(ValueError, '128 КиБ'):
            preview_chat(source, 'A', 'id', part + 'x')

    def test_chat_cancel_continues(self):
        source = SOURCE.replace('ctx.onStart(() -> { ctx.log("start"); });',
                                'ctx.onChat(c -> { c.cancel(); ctx.log(c.message()); });')
        self.assertEqual(preview_chat(source, 'A', 'id', '')['actions'],
                         [{'operation': 'cancel'}, {'operation': 'log', 'text': ''}])

    def test_permission_before_actions(self):
        with self.assertRaisesRegex(ValueError, 'нужен уровень 2, указан 1'):
            preview(SOURCE, 'say', 'Console', ['x' * 131073], level=1)
        for level in (2, 4):
            self.assertEqual(preview(SOURCE, 'say', 'A', [], level),
                             preview(SOURCE, 'say', 'A', []))
        for level in (-1, 5, True, 2.0, '2'):
            with self.subTest(level=level), self.assertRaisesRegex(ValueError, 'от 0 до 4'):
                preview(SOURCE, 'other', 'A', [], level)

    def test_repeated_parts_and_buffer_reset(self):
        source = SOURCE.replace('c.argument(31)', 'c.argument(0) + c.argument(0)')
        part = '🌲' * 16384
        self.assertEqual(preview(source, 'say', 'A', [part], 2)['actions'][-1]['text'], part * 2)
        with self.assertRaisesRegex(ValueError, '128 КиБ'):
            preview(source, 'say', 'A', [part + 'x'], 2)

    def test_order_fields_and_empty_reply(self):
        self.assertEqual(preview(SOURCE, 'say', 'Аня', ['два слова']), {
            'command': 'say', 'requiredLevel': 2, 'actions': [
                {'operation': 'log', 'text': 'Аня:say'},
                {'operation': 'broadcast', 'text': 'Текст: два слова'},
                {'operation': 'reply', 'text': ''},
            ]})

    def test_last_argument_and_no_reply(self):
        result = preview(SOURCE, 'say', 'A', [''] * 31 + ['конец'])
        self.assertEqual(result['actions'][-1]['text'], 'конец')
        self.assertEqual(preview(SOURCE, 'other', 'A', [])['actions'], [])

    def test_exact_name(self):
        with self.assertRaisesRegex(ValueError, 'не зарегистрирована'):
            preview(SOURCE, 'Say', 'A', [])

    def test_translator_refusal(self):
        with self.assertRaises(Refusal) as error:
            preview(SOURCE.replace('argument(31)', 'argument(32)'), 'other', 'A', [])
        self.assertEqual(error.exception.issue['code'], 'command-argument')

    def test_utf8_buffer_limit(self):
        args = [''] * 31 + ['я' * 65536]
        self.assertEqual(preview(SOURCE, 'say', 'A', args)['actions'][-1]['text'], args[-1])
        args[-1] += 'x'
        with self.assertRaisesRegex(ValueError, '128 КиБ'):
            preview(SOURCE, 'say', 'A', args)


class PreviewCliTests(unittest.TestCase):
    def welcome(self, mode, *extra):
        return subprocess.run([sys.executable, '-B', 'preview_command.py', mode,
                               'fixtures/welcome/Welcome.java', 'Аня', 'id-1', *extra],
                              cwd=Path(__file__).resolve().parent, capture_output=True, encoding='utf-8')

    def test_join_order_and_recipient(self):
        result = self.welcome('--join')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout), {'event': 'onJoin', 'actions': [
            {'operation': 'message', 'recipient': 'id-1', 'text': 'mod:join:1:Аня'},
            {'operation': 'message', 'recipient': 'id-1', 'text': 'mod:join:2:id-1'}]})

    def test_quit_only(self):
        result = self.welcome('--quit')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout), {'event': 'onQuit', 'actions': [
            {'operation': 'broadcast', 'text': 'mod:quit:Аня'}]})

    def test_event_modes_reject_extra_arguments(self):
        for extra in ['--join', '--chat', 'message']:
            self.assertEqual(self.welcome('--quit', extra).returncode, 2)

    def chat(self, *messages, fixture='chat/ChatAudit.java', options=()):
        return subprocess.run([sys.executable, '-B', 'preview_command.py', '--chat', *options,
                               '--', 'fixtures/' + fixture, 'Аня', 'id-1', *messages],
                              cwd=Path(__file__).resolve().parent, capture_output=True, encoding='utf-8')

    def test_chat_fixture(self):
        result = self.chat('- два слова 🌲')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout), {
            'event': 'onChat', 'cancelled': True, 'actions': [
                {'operation': 'broadcast', 'text': 'chat:first:Аня:- два слова 🌲'},
                {'operation': 'cancel'},
                {'operation': 'broadcast', 'text': 'chat:second:id-1:- два слова 🌲'},
                {'operation': 'cancel'}]})

    def test_chat_without_handlers(self):
        result = self.chat('', fixture='command/CommandAudit.java')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout),
                         {'event': 'onChat', 'cancelled': False, 'actions': []})

    def test_chat_bad_arguments(self):
        for result in (self.chat(), self.chat('a', 'b'), self.chat('a', options=('--level', '0'))):
            self.assertEqual(result.returncode, 2)
            self.assertEqual(result.stdout, '')
            self.assertIn('--chat', result.stderr)

    def invoke(self, level, *command):
        root = Path(__file__).resolve().parent
        options = [] if level is None else ['--level', str(level)]
        return subprocess.run([sys.executable, '-B', 'preview_command.py', *options, '--',
                               'fixtures/command/CommandAudit.java', *command],
                              cwd=root, capture_output=True, encoding='utf-8')

    def test_host_fixture(self):
        result = self.invoke(0, 'mod_echo', 'Первый', 'Русский "текст"', '🌲')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)['actions'][0],
                         {'operation': 'reply', 'text': 'mod_echo:Первый:Русский "текст":🌲'})
        allowed = self.invoke(4, 'mod_admin', 'Console')
        self.assertEqual(allowed.returncode, 0, allowed.stderr)
        self.assertEqual(allowed.stdout, self.invoke(None, 'mod_admin', 'Console').stdout)
        self.assertIn('operator-only', allowed.stdout)

    def test_refusal_has_no_output(self):
        for level in (0, 3, 5, -1, 'abc'):
            with self.subTest(level=level):
                result = self.invoke(level, 'mod_admin', 'Console')
                self.assertEqual(result.returncode, 2)
                self.assertEqual(result.stdout, '')
                if level in (0, 3):
                    self.assertIn('Недостаточно прав', result.stderr)


if __name__ == '__main__':
    unittest.main()
