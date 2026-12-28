#!/usr/bin/env python3
"""Синтетическая проверка HEAD/RETURN серверного такта без Java в PATH сервера."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import tempfile
from zipfile import ZipFile, ZipInfo

from check_bundles import check_port
from check_libraries import check
from check_server import Check, configure, digest, require, stop_server

STUBS = {
    'net.fabricmc.fabric.api.event.Event': 'public abstract class Event<T> { public abstract void register(T handler); }',
    'net.fabricmc.fabric.api.event.lifecycle.v1.ServerTickEvents': '''
        import net.fabricmc.fabric.api.event.Event;
        import net.minecraft.server.MinecraftServer;
        public class ServerTickEvents {
            public interface StartTick { void onStartTick(MinecraftServer server); }
            public interface EndTick { void onEndTick(MinecraftServer server); }
            public static final Event<StartTick> START_SERVER_TICK = null;
            public static final Event<EndTick> END_SERVER_TICK = null;
        }''',
    'net.fabricmc.api.ModInitializer': 'public interface ModInitializer { void onInitialize(); }',
    'net.minecraft.server.MinecraftServer': 'public class MinecraftServer {}',
    'org.spongepowered.asm.mixin.Mixin': '''
        import java.lang.annotation.*;
        @Retention(RetentionPolicy.CLASS) @Target(ElementType.TYPE)
        public @interface Mixin { Class<?>[] value(); }''',
    'org.spongepowered.asm.mixin.injection.Inject': '''
        import java.lang.annotation.*;
        @Retention(RetentionPolicy.RUNTIME) @Target(ElementType.METHOD)
        public @interface Inject {
            String[] method(); At[] at(); boolean cancellable() default false;
            int require() default -1; int expect() default -1; int allow() default -1;
        }''',
    'org.spongepowered.asm.mixin.injection.At': '''
        import java.lang.annotation.*;
        @Retention(RetentionPolicy.RUNTIME)
        public @interface At {
            enum Shift { NONE, BY }
            String value(); Shift shift() default Shift.NONE; int by() default 0;
        }''',
    'org.spongepowered.asm.mixin.injection.callback.CallbackInfo': 'public class CallbackInfo {}',
}
MAIN = '''
public class Main implements net.fabricmc.api.ModInitializer {
    private static int ticks;
    public static boolean odd() { return (++ticks & 1) != 0; }
    public void onInitialize() { System.out.println("tick probe init"); }
}
'''
OBSERVER = '''
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

@Mixin(net.minecraft.server.MinecraftServer.class)
public class TickObserver {
    @Inject(method={"tickServer(Ljava/util/function/BooleanSupplier;)V"}, at={@At("HEAD")})
    private void beforeTick(CallbackInfo ci) { System.out.println("tick probe head"); }

    @Inject(method={"tickServer(Ljava/util/function/BooleanSupplier;)V"}, at={@At("RETURN")})
    private void afterTick(CallbackInfo ci) { System.out.println("tick probe return"); }
}
'''
# Меняем только один признак. В частности, первый обработчик остаётся корректным
# при неизвестной точке второго: частичный запуск должен быть запрещён.
CONDITIONAL = OBSERVER.replace('tickServer(Ljava/util/function/BooleanSupplier;)V', 'tickServer', 1).replace(
    'System.out.println("tick probe head");', '''
        if (Main.odd()) System.out.println("tick probe odd");
        else System.out.println("tick probe even");
        System.out.println("tick probe head");''')
NEGATIVE = {
    'wrong-descriptor': ('tickServer(Ljava/util/function/BooleanSupplier;)V', 'tickServer()V'),
    'stack-value': ('System.out.println("tick probe head")', 'System.out.println(Main.odd() ? "tick probe odd" : "tick probe even")'),
    'conditional-ci': ('System.out.println', 'if (ci == null) System.out.println'),
    'target': ('tickServer(', 'otherMethod('),
    'cancellable': ('at={@At("HEAD")}', 'at={@At("HEAD")}, cancellable=true'),
    'require': ('at={@At("HEAD")}', 'at={@At("HEAD")}, require=2'),
    'expect': ('at={@At("HEAD")}', 'at={@At("HEAD")}, expect=2'),
    'allow': ('at={@At("HEAD")}', 'at={@At("HEAD")}, allow=2'),
    'unknown-at': ('@At("RETURN")', '@At("UNKNOWN")'),
    'shift-by': ('@At("RETURN")', '@At(value="RETURN", shift=At.Shift.BY, by=1)'),
    'read-ci': ('System.out.println', 'CallbackInfo copy = ci; System.out.println'),
    'field': ('class TickObserver {', 'class TickObserver { private int extra;'),
}
REASONS = {
    'wrong-descriptor': 'Inject: другой метод', 'target': 'Inject: другой метод',
    'stack-value': 'Mixin: ожидается кадр с пустым стеком',
    'conditional-ci': 'Mixin: неподдерживаемая инструкция условного наблюдателя',
    'cancellable': 'cancellable=false', 'unknown-at': 'At: допустимы только HEAD и RETURN',
    'shift-by': 'At: ожидается строка value',
    'require': 'только require=1', 'expect': 'только expect=1', 'allow': 'только allow=1',
    'read-ci': 'доступ к this и CallbackInfo', 'field': 'класс без полей и интерфейсов',
}
EVENT = re.compile(r'\btick probe ([^\r\n]*)')


def build_probe(javac, root, path, observer, peer=None, *, max_shift_by=None):
    classes = root/'classes'
    classes.mkdir(parents=True)
    sources = []
    main = MAIN
    if peer:
        main = '''import net.fabricmc.fabric.api.event.lifecycle.v1.ServerTickEvents;
        public class Main implements net.fabricmc.api.ModInitializer {
            public void onInitialize() {
                ServerTickEvents.START_SERVER_TICK.register(server -> System.out.println("pair PEER start"));
                ServerTickEvents.END_SERVER_TICK.register(server -> System.out.println("pair PEER end"));
            }
        }'''.replace('PEER',peer)
        observer = observer.replace('tick probe ', 'pair '+peer+' ')
    for name, body in {**STUBS, 'probe.Main': main, 'probe.TickObserver': observer}.items():
        source = root/(name.replace('.', '/') + '.java')
        source.parent.mkdir(parents=True, exist_ok=True)
        source.write_text(f'package {name.rsplit(".", 1)[0]};\n{body}\n', encoding='utf-8')
        sources.append(source)
    subprocess.run([javac, '-proc:none', '--release', '17', '-classpath', classes,
                    '-d', classes, *sources], cwd=root, check=True, timeout=60)
    metadata = dict(schemaVersion=1, id='tick_probe', version='1.0.0', environment='server',
                    entrypoints={'main': ['probe.Main']}, mixins=['probe.json'])
    config = {'package': 'probe', 'server': ['TickObserver'], 'required': True}
    if max_shift_by is not None:
        config['injectors'] = {'maxShiftBy': max_shift_by}
    if peer:
        metadata['id'] += '_'+peer
    with ZipFile(path, 'w') as archive:
        archive.writestr(ZipInfo('fabric.mod.json'), json.dumps(metadata))
        archive.writestr(ZipInfo('probe.json'), json.dumps(config))
        for name in ('probe/Main.class', 'probe/TickObserver.class'):
            archive.writestr(ZipInfo(name), (classes/name).read_bytes())


def wait_ticks(session):
    offset = len(session.log.read_text(encoding='utf-8', errors='replace'))
    for _ in range(3):
        session.wait_log('tick probe return', offset)
        offset = len(session.log.read_text(encoding='utf-8', errors='replace'))


def global_order(args, root, binary, report):
    work = root/'pair'
    for folder in ('config','plugins','mods','empty-path'):
        (work/folder).mkdir(parents=True)
    for peer in ('a','b'):
        build_probe(args.javac, root/peer, work/'mods'/(peer+'.jar'), OBSERVER, peer)
    port = args.port + 1
    check_port(port)
    env = configure(work, port)
    log = args.output/'pair.log'
    with log.open('wb') as stream:
        server = subprocess.Popen([binary], cwd=work, env=env, stdin=subprocess.PIPE, stdout=stream,
                                  stderr=subprocess.STDOUT, text=True, start_new_session=True)
    try:
        session = Check(server,report,log)
        session.wait_log('Готово (',timeout=120)
        for _ in range(4):
            session.wait_log('pair b return',len(log.read_text(encoding='utf-8')))
    finally:
        report['pair_stop'] = stop_server(server)
    require(server.returncode == 0, 'остановка сервера с двумя модами')
    sequence = re.findall(r'\bpair ([ab]) (head|start|end|return)\b',log.read_text(encoding='utf-8'))
    expected = [(peer, phase) for phase in ('head','start','end','return') for peer in ('a','b')]
    ticks = len(sequence)//len(expected)
    require(ticks >= 4 and sequence == expected*ticks, f'порядок двух модов: {sequence[:24]}')
    report['pair_ticks'] = ticks


def launch(binary, work, env, out, report):
    log = out/'active.log'
    check_port(report['port'])
    with log.open('wb') as stream:
        server = subprocess.Popen([binary], cwd=work, env=env, stdin=subprocess.PIPE, stdout=stream,
                                  stderr=subprocess.STDOUT, text=True, start_new_session=True)
    try:
        session = Check(server, report, log)
        session.wait_log('Готово (', timeout=120)
        session.wait_log('tick probe init')
        session.console('plugman list', 'Загружено (1): tick_probe')
        wait_ticks(session)
        session.console('plugman reload tick_probe', 'tick probe init', 'перезагружен tick_probe')
        session.console('plugman list', 'Загружено (1): tick_probe')
        wait_ticks(session)
    finally:
        report['active'] = dict(stop=stop_server(server), exit=server.returncode)
    require(report['active'] == dict(stop='stop-and-stdin-eof', exit=0), 'остановка сервера')
    text = log.read_text(encoding='utf-8')
    require('panicked at' not in text, 'паника сервера')
    events = EVENT.findall(text)
    require(events[:1] == ['init'] and events.count('init') == 2, 'ожидалось два запуска')
    reload_at = events.index('init', 1)
    for phase, sequence in [('startup', events[1:reload_at]), ('reload', events[reload_at+1:])]:
        pairs = len(sequence) // 3
        expected = [item for i in range(pairs) for item in ('even' if i % 2 else 'odd', 'head', 'return')]
        require(pairs >= 3 and sequence == expected,
                f'{phase}: нарушен порядок HEAD/RETURN: {sequence}')
        report['active'][phase] = pairs


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--port', type=int, default=26958)
    parser.add_argument('--javac', default='javac')
    args = parser.parse_args()
    check_port(args.port)
    binary = args.binary.resolve(strict=True)
    javac = Path(args.javac).resolve(strict=True) if '/' in args.javac else args.javac
    args.output.mkdir(parents=True, exist_ok=False)
    report = dict(sha256=digest(binary), port=args.port, jars={}, checks=[], commands=[], rows=[])
    with tempfile.TemporaryDirectory(prefix='mcsa-inject-') as name:
        root = Path(name)
        work = root/'server'
        for folder in ('config', 'plugins', 'mods', 'empty-path'):
            (work/folder).mkdir(parents=True)
        path = work/'mods/tick_probe.jar'
        params = (binary, work, configure(work, args.port), args.output, report)
        try:
            cases = {case: OBSERVER.replace(old, new, 1) for case, (old, new) in NEGATIVE.items()}
            positives = {
                'short': OBSERVER.replace('tickServer(Ljava/util/function/BooleanSupplier;)V', 'tickServer'),
                'branch': CONDITIONAL.replace('"tickServer"', '"tickServer(Ljava/util/function/BooleanSupplier;)V"'),
                'valid': CONDITIONAL.replace('at={@At("HEAD")}', 'at={@At("HEAD")}, require=1, expect=1, allow=1'),
            }
            for case, source in {**cases, **positives}.items():
                build_probe(javac, root/case, path, source, max_shift_by=5 if case == 'shift-by' else None)
                report['jars'][case] = digest(path)
                if case in positives:
                    check(*params, case, 0, 'OK  mods/tick_probe.jar', 'tick_probe', 'Перевод прошли 1 из 1')
                else:
                    check(*params, case, 1, 'ОШИБКА  mods/tick_probe.jar', 'Перевод прошли 0 из 1', REASONS[case])
                text = (args.output/f'{case}.log').read_text(encoding='utf-8')
                require(not EVENT.search(text), f'{case}: запуск во время проверки')
            launch(*params)
            require(digest(path) == report['jars']['valid'], 'изменился файл пробы')
            global_order(args,root,binary,report)
            report['passed'] = True
        finally:
            (args.output/'result.json').write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding='utf-8')
    print('Проверки HEAD/RETURN, перезагрузки и остановки прошли.')


if __name__ == '__main__':
    main()
