import unittest

from preview_command import Refusal, preview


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


if __name__ == '__main__':
    unittest.main()
