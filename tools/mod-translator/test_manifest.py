import io
import json
from contextlib import redirect_stderr
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from translate import main


class ManifestDiagnostics(unittest.TestCase):
    def test_nested_arrays_refused_with_json_report(self):
        with TemporaryDirectory() as root:
            project = Path(root) / 'project'
            project.mkdir()
            report = Path(root) / 'report.json'
            # Даже в пределах 16 КиБ глубина массива может исчерпать стек tomllib.
            text = 'name = ' + '[' * 6000 + '0' + ']' * 6000
            (project / 'mod.toml').write_text(text, encoding='utf-8')
            with redirect_stderr(io.StringIO()) as stderr:
                status = main([str(project), '--check-only', '--report', str(report)])
            self.assertEqual(status, 2)
            result = json.loads(report.read_text(encoding='utf-8'))
            self.assertFalse(result['ok'])
            self.assertEqual(result['issue']['code'], 'manifest')
            self.assertIn('mod.toml', stderr.getvalue())

    def test_invalid_toml_keeps_parser_diagnostic(self):
        with TemporaryDirectory() as root:
            (Path(root) / 'mod.toml').write_text('name = ]', encoding='utf-8')
            with redirect_stderr(io.StringIO()) as stderr:
                status = main([root, '--check-only'])
            self.assertEqual(status, 2)
            self.assertIn('Неверный mod.toml', stderr.getvalue())
