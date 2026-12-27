#!/usr/bin/env python3
"""Проверка и перевод Bukkit JAR в компонент MCSheriffAnya."""
import argparse
import concurrent.futures
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.request
import zipfile
from build_guard import run as guarded_run
from decimal_runtime import port_decimals

ROOT = Path(__file__).resolve().parent
REPO = ROOT.parent.parent
TARGET = ROOT / "target"
CHAIN = ROOT / ".toolchain"
GRADLE_WRAPPER = REPO / "android/gradlew"
GRADLE_INPUTS = (
    ROOT / "build.gradle", ROOT / "settings.gradle", ROOT / "gradle.lockfile",
    GRADLE_WRAPPER, REPO / "android/gradle/wrapper/gradle-wrapper.jar",
    REPO / "android/gradle/wrapper/gradle-wrapper.properties",
)
PACKAGES = {
    "wasi-sdk-34.0-x86_64-linux": "https://github.com/WebAssembly/wasi-sdk/releases/download/wasi-sdk-34/wasi-sdk-34.0-x86_64-linux.tar.gz",
    "wasm-tools-1.262.0-x86_64-linux": "https://github.com/bytecodealliance/wasm-tools/releases/download/v1.262.0/wasm-tools-1.262.0-x86_64-linux.tar.gz",
    "wit-bindgen-0.63.0-x86_64-linux": "https://github.com/bytecodealliance/wit-bindgen/releases/download/v0.63.0/wit-bindgen-0.63.0-x86_64-linux.tar.gz",
}

def run(*args, **kwargs):
    guarded_run([str(a) for a in args], check=True, **kwargs)


def javac_version(path):
    result = subprocess.run([str(path), "-version"], stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, text=True, errors="replace", timeout=5)
    match = re.search(r"^javac (?:1\.)?(\d+)", result.stdout, re.M)
    return int(match[1]) if result.returncode == 0 and match else None


def dispatch_javac(required):
    override = os.environ.get("MCSA_TRANSLATOR_JAVAC")
    if override:
        try:
            version = javac_version(override)
        except (OSError, subprocess.TimeoutExpired) as error:
            raise ValueError(f"Не удалось проверить MCSA_TRANSLATOR_JAVAC: {error}") from error
        if version is None:
            raise ValueError("Не удалось определить версию javac из MCSA_TRANSLATOR_JAVAC.")
        if version < required:
            raise ValueError(f"MCSA_TRANSLATOR_JAVAC указывает на javac {version}. "
                             f"JAR требует javac {required} или новее.")
        return override
    candidates = [shutil.which("javac")]
    if java_home := os.environ.get("JAVA_HOME"):
        candidates.append(shutil.which(str(Path(java_home) / "bin/javac")))
    candidates.extend(sorted(Path("/usr/lib/jvm").glob("*/bin/javac")))
    seen = set()
    for candidate in filter(None, candidates):
        path = Path(candidate).resolve()
        if path in seen:
            continue
        seen.add(path)
        try:
            version = javac_version(path)
        except (OSError, subprocess.TimeoutExpired):
            continue
        if version is not None and version >= required:
            return str(path)
    raise ValueError(f"JAR требует javac {required} или новее. Укажите его через MCSA_TRANSLATOR_JAVAC.")


def bootstrap_wasm_toolchain():
    def fetch(item):
        name, url = item
        if (CHAIN / name).is_dir():
            return
        CHAIN.mkdir(exist_ok=True)
        archive = CHAIN / (name + ".tar.gz")
        print("Загрузка инструмента:", name, flush=True)
        urllib.request.urlretrieve(url, archive)
        with tarfile.open(archive) as tar:
            tar.extractall(CHAIN, filter="data")
        archive.unlink()
    with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
        list(pool.map(fetch, PACKAGES.items()))


def bootstrap(toolchain=True):
    TARGET.mkdir(exist_ok=True)
    run(GRADLE_WRAPPER, "--no-daemon", "--console=plain", "--quiet",
        "--project-dir", ROOT, "--project-cache-dir", TARGET / "gradle",
        f"-PtranslatorOutput={TARGET}", "buildSdk")
    if toolchain:
        bootstrap_wasm_toolchain()


def port_throwable_runtime(c):
    source = c / "classes/java/lang/Throwable.c"
    if not source.is_file():
        return
    text = source.read_text()
    if not any(f"meth_jl_Throwable_{method}(" in text for method in ("getSuppressed", "addSuppressed")):
        return
    hook = "void meth_jl_Throwable_initNativeException(void* teavm_this_) {\n    return;\n}"
    if (text.count(hook) != 1
            or '#include "../../../arrays/classes/java/lang/Throwable.h"' not in text
            or "fld_suppressed" not in text):
        raise ValueError("Неизвестный ABI TeaVM Throwable: не удалось инициализировать массив исключений")
    # В C-выводе TeaVM 0.12.3 поле остаётся NULL, но оба метода ожидают массив.
    replacement = """void meth_jl_Throwable_initNativeException(void* teavm_this_) {
    TEAVM_ALLOC_STACK(INT32_C(1));
    TEAVM_GC_ROOT(INT32_C(0), teavm_this_);
    TeaVM_Array* empty = meth_otr_Allocator_allocateArray(&Arr_jl_Throwable_Cls, INT32_C(0));
    teavm_gc_writeBarrier(teavm_this_);
    TEAVM_FIELD(teavm_this_, cls_jl_Throwable, fld_suppressed) = empty;
    TEAVM_RELEASE_STACK;
}"""
    allocator = '#include "../../org/teavm/runtime/Allocator.h"'
    if allocator not in text:
        text = allocator + "\n" + text
    source.write_text(text.replace(hook, replacement))


def port_runtime(c):
    port_throwable_runtime(c)
    port_decimals(c)
    # Только перенос платформенной части TeaVM; код плагина не исполняется на JVM.
    p = c / "definitions.h"
    p.write_text(p.read_text().replace("#ifdef __GNUC__", "#if defined(__GNUC__) && !defined(__wasi__)") + "\n#if defined(__wasi__)\n#include <stdalign.h>\n#endif\n")
    p = c / "exceptions.h"
    p.write_text(p.read_text().replace("#define TEAVM_UNREACHABLE return;", "#define TEAVM_UNREACHABLE __builtin_unreachable();"))
    p = c / "memory.c"
    fallback = """
#if defined(__wasi__)
static void* teavm_virtualAlloc(int64_t size) { void *p=calloc(1,size); if(!p)abort(); return p; }
static void teavm_virtualCommit(void* p,int64_t size) { (void)p;(void)size; }
static void teavm_virtualUncommit(void* p,int64_t size) { memset(p,0,size); }
static int64_t teavm_pageSize(void) { return 65536; }
#endif
"""
    p.write_text(p.read_text().replace("static int64_t teavm_pageCount", fallback + "static int64_t teavm_pageCount"))
    p = c / "fiber.c"
    p.write_text(p.read_text() + "\n#if defined(__wasi__)\nvoid teavm_waitFor(int64_t timeout) { (void)timeout;abort(); }\nvoid teavm_interrupt(void) {}\n#endif\n")
    p = c / "time.c"
    p.write_text(p.read_text() + """
#if defined(__wasi__)
int64_t teavm_currentTimeMillis(void) { struct timespec t;clock_gettime(CLOCK_REALTIME,&t);return (int64_t)t.tv_sec*1000+t.tv_nsec/1000000; }
int64_t teavm_currentTimeNano(void) { struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return (int64_t)t.tv_sec*1000000000+t.tv_nsec; }
#endif
""")
    p = c / "main.c"
    p.write_text(p.read_text().replace("int main(int argc, char** argv)", "int teavm_main(int argc, char** argv)"))


def translate(jar, output, check_only=False, report=None, staged_block_break=False, adapter=None, staged_block_place=False):
    if jar.stat().st_size > 64 * 1024 * 1024:
        raise ValueError("JAR больше 64 МиБ")
    with tempfile.TemporaryDirectory(prefix="translate-", dir=TARGET) as temp:
        work = Path(temp)
        cp = str(TARGET / "tool") + os.pathsep + str(TARGET / "lib/*")
        normalized = work / "normalized.jar"
        run("java", "-cp", cp, "ru.mcsa.translator.Normalize", jar, normalized)
        run("java", "-cp", cp, "ru.mcsa.translator.Inspect", normalized, work, TARGET / "mcsa-bukkit.jar", *([report.resolve()] if report else []))
        if check_only:
            return
        import tomllib
        manifest = tomllib.loads((work / "plugin.toml").read_text())
        dest = output / manifest["name"]
        if dest.exists():
            raise ValueError("Папка уже существует; перевод не перезаписывает данные: " + str(dest))
        compiler = dispatch_javac(int((work / "javac-minimum.txt").read_text()))
        print("Компилятор обработчиков:", compiler, flush=True)
        # Убираем манифест Class-Path и service providers: TeaVM не должен загружать
        # расширения компилятора из входного JAR на JVM переводчика.
        compiler_jar = work / "input-classes.jar"
        mapped = work / "mapped.jar"
        run("java", "-cp", cp, "ru.mcsa.translator.Normalize", normalized, mapped, "remap")
        with zipfile.ZipFile(mapped) as source, zipfile.ZipFile(compiler_jar, "w") as clean:
            for entry in source.infolist():
                if entry.filename.endswith(".class") and not entry.filename.startswith("META-INF/"):
                    clean.writestr(entry.filename, source.read(entry))
        mapped_sdk = work / "sdk.jar"
        run("java", "-cp", cp, "ru.mcsa.translator.Normalize", TARGET / "mcsa-bukkit.jar", mapped_sdk, "remap")
        classes = work / "classes"
        classes.mkdir()
        run(compiler, "-proc:none", "--release", "11", "-encoding", "UTF-8", "-cp", str(TARGET / "mcsa-bukkit.jar") + os.pathsep + str(compiler_jar), "-d", classes, work / "src/mcsa/generated/Main.java")
        run("java", "-Xmx1g", "-cp", cp, "ru.mcsa.translator.Compile", work / "c", classes, mapped_sdk, compiler_jar)
        port_runtime(work / "c")
        wit = work / "wit"
        wit_package = REPO / "wit/mcsa-api.wit"
        if staged_block_place:
            from place_priority_wit import prepare
            wit_package = prepare(work / "place-priority-package")
        elif staged_block_break:
            from priority_wit import prepare
            wit_package = prepare(work / "priority-package")
        run(CHAIN / "wit-bindgen-0.63.0-x86_64-linux/wit-bindgen", "c", "--world", "staged-place-bukkit-plugin" if staged_block_place else "staged-bukkit-plugin" if staged_block_break else "bukkit-plugin", "--rename-world", "plugin", "--out-dir", wit, wit_package)
        # Java требует переполнения по модулю; поля и представления TeaVM разделяют память.
        run(CHAIN / "wasi-sdk-34.0-x86_64-linux/bin/clang", "--target=wasm32-wasip2", "-mexec-model=reactor", "-O2", "-fwrapv", "-fno-strict-aliasing", "-mllvm", "-wasm-enable-sjlj", "-mllvm", "-wasm-use-legacy-eh=false", "-mexception-handling", "-Wno-parentheses-equality", "-Wno-pointer-sign", "-Wno-unused-value", *(["-DMCSA_STAGED_BLOCK_BREAK=1"] if staged_block_break or staged_block_place else []), *(["-DMCSA_STAGED_BLOCK_PLACE=1"] if staged_block_place else []), "-include", ROOT / "bridge.h", "-I", wit, work / "c/all.c", adapter or ROOT / "adapter.c", wit / "plugin.c", wit / "plugin_component_type.o", "-Wl,--max-memory=33554432", "-Wl,-z,stack-size=1048576", "-lsetjmp", "-lm", "-o", work / "plugin.wasm")
        run(CHAIN / "wasm-tools-1.262.0-x86_64-linux/wasm-tools", "validate", "--features", "all", work / "plugin.wasm")
        output.mkdir(parents=True, exist_ok=True)
        # Публикация только полностью собранного компонента, без изменения существующих плагинов.
        with tempfile.TemporaryDirectory(prefix=".java-stage-", dir=output) as staging:
            stage = Path(staging) / manifest["name"]
            stage.mkdir()
            for name in ["plugin.wasm", "plugin.toml"]:
                shutil.copyfile(work / name, stage / name)
            (stage / "data").mkdir()
            if (work / "default-config.yml").exists():
                shutil.copyfile(work / "default-config.yml", stage / "data/config.yml")
            stage.rename(dest)
        print("Готово:", dest, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("jar", type=Path, nargs="?")
    parser.add_argument("--output", type=Path, default=Path("plugins"), help="Корневая папка плагинов")
    parser.add_argument("--check-only", action="store_true", help="Только статическая проверка; без гарантии компиляции TeaVM")
    parser.add_argument("--report", type=Path, help="JSON: точные отсутствующие API и места обращений, в том числе при отказе")
    parser.add_argument("--staged-block-break", action="store_true", help="Необязательный prototype только native BlockBreakEvent")
    parser.add_argument("--staged-block-place", action="store_true", help="Ограниченный native BlockPlaceEvent с двумя состояниями")
    parser.add_argument("--build-sdk", action="store_true", help="Собрать SDK и инструменты без перевода")
    args = parser.parse_args()
    try:
        bootstrap(toolchain=bool(args.jar and not args.check_only))
        if args.jar:
            translate(args.jar.resolve(), args.output.resolve(), args.check_only, args.report, args.staged_block_break, staged_block_place=args.staged_block_place)
        elif not args.build_sdk:
            parser.error("нужен JAR или --build-sdk")
    except (subprocess.CalledProcessError, OSError, ValueError) as error:
        print("ОТКАЗ:", error, file=sys.stderr)
        return 2
    return 0

if __name__ == "__main__":
    sys.exit(main())
