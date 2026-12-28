#!/usr/bin/env python3
"""Сборка и последовательный запуск двух вариантов диагностического мода."""
import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
from zipfile import ZipFile, ZipInfo

from check_bundles import check_port
from check_injections import STUBS
from check_server import Check, configure, digest, require, stop_server

HERE = Path(__file__).resolve().parent
LABELS = ('startup-order environment loader metadata version alias custom enumeration strings math '
          'list set tick-start tick-end inject-head inject-return').split()
LABELS += [f'{prefix}-{n}' for prefix in ['java','collection'] for n in range(8)]
LABELS += ['containers','description','people','output']
LABELS += ['environments','environment-name','game-version','version-parse']


def build(args, root, profile):
    full = profile == 'full'
    classes = root/'classes'
    classes.mkdir(parents=True)
    sources = [HERE/'diagnostic'/name for name in ['Diagnostics.java','JavaChecks.java','CollectionChecks.java']]
    if full:
        sources.append(HERE/'diagnostic/TickObserver.java')
        for name, body in STUBS.items():
            if not name.startswith('org.spongepowered.'): continue
            source = root/(name.replace('.', '/') + '.java')
            source.parent.mkdir(parents=True, exist_ok=True)
            source.write_text(f'package {name.rsplit(".", 1)[0]};\n{body}\n', encoding='utf-8')
            sources.append(source)
    constants = root/'Profile.java'
    constants.write_text('package diagnostic; final class Profile { static final boolean MIXIN = '
                         + str(full).lower() + '; static final String NAME = "' + profile + '"; }\n')
    subprocess.run([args.javac, '--release', '25', '-encoding', 'UTF-8', '-proc:none', '-classpath',
                    args.contracts, '-d', classes, constants, *sources], check=True, timeout=60)
    meta = dict(schemaVersion=1, id='mcsa_diagnostic', version='1.0.0', environment='server',
                name='MCSA Diagnostic', description='API test', authors=['MCSA'], contributors=['Probe'],
                license='LicenseRef-Probe',
                provides=['mcsa_probe_alias'], custom={'probe:enabled': True},
                entrypoints={'main':['diagnostic.Diagnostics'], 'server':['diagnostic.Diagnostics']},
                depends={'minecraft':['1.21.11','26.3'], 'java':'>=25', 'fabricloader':'*'})
    jar = args.output/f'mcsa-diagnostic-{profile}.jar'
    with ZipFile(jar, 'x') as out:
        if full:
            meta['mixins'] = ['diagnostic.json']
            out.writestr(ZipInfo('diagnostic.json'), json.dumps({'package':'diagnostic','required':True,
                'server':['TickObserver'], 'injectors':{'defaultRequire':1, 'maxShiftBy':5},
                'overwrites':{'requireAnnotations':True}}))
        out.writestr(ZipInfo('fabric.mod.json'), json.dumps(meta))
        for path in sorted((classes/'diagnostic').glob('*.class')):
            out.writestr(ZipInfo('diagnostic/'+path.name), path.read_bytes())
    return jar


def build_companion(args):
    # UUID доступен через Bukkit. Проверяем его отдельным плагином, без
    # зависимости основного мода от Bukkit и без общей загрузки двух профилей.
    with tempfile.TemporaryDirectory(prefix='mcsa-uuid-') as name:
        classes = Path(name)
        subprocess.run([args.javac, '--release','25','-encoding','UTF-8','-proc:none','-classpath',
                        args.contracts,'-d',classes,HERE/'diagnostic/PluginChecks.java'],check=True,timeout=60)
        jar = args.output/'mcsa-diagnostic-bukkit.jar'
        with ZipFile(jar, 'x') as out:
            out.writestr(ZipInfo('plugin.yml'), 'name: DiagnosticChecks\nversion: 1.0.0\nmain: diagnostic.PluginChecks\n')
            out.writestr(ZipInfo('diagnostic/PluginChecks.class'), (classes/'diagnostic/PluginChecks.class').read_bytes())
        return digest(jar)


def run(args, profile, port, result):
    out = args.output/profile
    out.mkdir()
    with tempfile.TemporaryDirectory(prefix='mcsa-diagnostic-') as name:
        root = Path(name)
        jar = build(args, root, profile)
        result['sha256'] = digest(jar)
        work = root/'server'
        for folder in ('config','plugins','mods','empty-path'):
            (work/folder).mkdir(parents=True)
        shutil.copyfile(jar, work/'mods'/jar.name)
        env = configure(work, port)
        pre = subprocess.run([args.binary, '--check-jars'], cwd=work, env=env, capture_output=True, timeout=30)
        (out/'preflight.log').write_bytes(pre.stdout+pre.stderr)
        result['preflight'] = pre.returncode
        require(pre.returncode == 0 and b'OK  mods/' in pre.stdout, f'{profile}: отказ загрузчика, см. {out}/preflight.log')
        check_port(port)
        log = out/'server.log'
        with log.open('wb') as stream:
            server = subprocess.Popen([args.binary], cwd=work, env=env, stdin=subprocess.PIPE, stdout=stream,
                                      stderr=subprocess.STDOUT, text=True, start_new_session=True)
        try:
            session = Check(server,result,log)
            session.wait_log('Готово (',timeout=120)
            session.wait_log('MCSA-CHECK DONE',timeout=15)
            session.console('plugman reload mcsa_diagnostic','перезагружен mcsa_diagnostic','MCSA-CHECK DONE')
        finally:
            result['stop'] = stop_server(server)
            result['exit'] = server.returncode
            text = log.read_text(encoding='utf-8', errors='replace')
            rows = re.findall(r'MCSA-CHECK (\d+) (\S+) (PASS|FAIL|SKIP)', text)
            result['stages'] = rows
        expected = [(str(i),label,'SKIP' if profile == 'api' and i in (15,16) else 'PASS')
                    for i,label in enumerate(LABELS,1)]
        require(rows == expected*2, f'{profile}: порядок или результат проверок')
        require(text.count('MCSA-PRINT') == 2, 'нет вывода println(Object)')
        require(text.count('MCSA-CHECK BEGIN '+profile) == 2 and
                text.count('MCSA-CHECK DONE failed=0 skipped='+('2' if profile=='api' else '0')) == 2, 'сводка')
        require('MCSA-EVENT stopping' in text and 'MCSA-EVENT stopped' in text, 'нет событий остановки')
        require(server.returncode == 0 and 'panicked at' not in text and digest(work/'mods'/jar.name)==digest(jar), 'остановка')
        result['passed'] = True


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--contracts', type=Path, required=True, help='build/classes/java/contracts собственных проб')
    parser.add_argument('--binary',type=Path,required=True)
    parser.add_argument('--output',type=Path,required=True)
    parser.add_argument('--port',type=int,default=26930)
    parser.add_argument('--javac',default='javac')
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    args.contracts = args.contracts.resolve(strict=True)
    args.output.mkdir(parents=True,exist_ok=False)
    report = {'binary':digest(args.binary)}
    errors = []
    for i,profile in enumerate(['full','api']):
        result = report[profile] = dict(passed=False,checks=[],commands=[],rows=[],stages=[])
        try:
            run(args,profile,args.port+i,result)
            print(profile, 'PASS', len(result['stages']), 'шагов с учётом перезагрузки')
        except Exception as error:
            result['error'] = str(error)
            errors.append(str(error))
        finally:
            (args.output/'report.json').write_text(json.dumps(report,ensure_ascii=False,indent=2),encoding='utf-8')
    report['companion_sha256'] = build_companion(args)
    (args.output/'report.json').write_text(json.dumps(report,ensure_ascii=False,indent=2),encoding='utf-8')
    if errors: raise SystemExit('\n'.join(errors))


if __name__ == '__main__':
    main()
