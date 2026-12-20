package ru.sheriffanya.launcher;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Locale;

import static java.nio.file.LinkOption.NOFOLLOW_LINKS;
import static ru.sheriffanya.launcher.Launcher.failure;

/** Явная разовая подготовка. Обычный запуск ядра не ищет переводчик или JDK. */
final class PrepareBukkit {
    private PrepareBukkit() {}

    static int run(Path cwd, String[] args) throws Exception {
        if (args.length < 2 || args.length > 3 || !args[0].equals("--prepare-bukkit") || args[1].isBlank()) {
            throw failure("Использование: java -jar server.jar --prepare-bukkit файл.jar [папка-проекта]");
        }
        String root = args.length == 3 ? args[2] : Launcher.setting("MCSA_TRANSLATOR_ROOT");
        if (root == null || root.isBlank()) {
            throw failure("Укажите доверенную папку исходников MCSheriffAnya после JAR или в MCSA_TRANSLATOR_ROOT.");
        }
        String arch = System.getProperty("os.arch", "");
        if (!System.getProperty("os.name", "").equals("Linux") || !(arch.equals("amd64") || arch.equals("x86_64"))) {
            throw failure("Для перевода Bukkit в WASM нужен Linux x86_64. Готовую папку плагина можно перенести.");
        }
        Path server = cwd.toRealPath();
        Path request = server.resolve(args[1]);
        Path jar = request.normalize();
        if (!Files.isRegularFile(jar, NOFOLLOW_LINKS)
                || !jar.getFileName().toString().toLowerCase(Locale.ROOT).endsWith(".jar")
                || !jar.equals(request.toRealPath())
                || !Files.getAttribute(jar, "unix:nlink", NOFOLLOW_LINKS).equals(1)
                || Files.size(jar) == 0 || Files.size(jar) > 64L * 1024 * 1024) {
            throw failure("Нужен непустой обычный файл .jar до 64 МиБ без ссылок.");
        }
        if (jar.startsWith(server.resolve("plugins")) || jar.startsWith(server.resolve("mods"))) {
            throw failure("Поместите исходный JAR вне plugins/ и mods/, чтобы ядро не загрузило его дважды.");
        }
        // Доверие задаёт администратор. Ничего не ищем рядом с сервером или входным JAR.
        Path project = server.resolve(root);
        Path script = project.resolve("tools/plugin-translator/translate.py");
        Path wrapper = project.resolve("android/gradlew");
        if (!trustedFile(script) || !trustedFile(wrapper) || !Files.isExecutable(wrapper)
                || !trustedFile(project.resolve("wit/mcsa-api.wit"))) {
            throw failure("Проверьте папку исходников MCSheriffAnya с переводчиком, android/gradlew и wit/.");
        }

        Path home = Path.of(System.getProperty("java.home")).toRealPath();
        String override = System.getenv("MCSA_TRANSLATOR_JAVAC");
        Path compiler = override == null || override.isBlank() ? home.resolve("bin/javac") : Path.of(override);
        if (!Files.isExecutable(home.resolve("bin/java")) || !compiler.isAbsolute()
                || !Files.isRegularFile(compiler) || !Files.isExecutable(compiler)) {
            throw failure("Запустите команду через JDK 17+ с javac или укажите полный путь MCSA_TRANSLATOR_JAVAC.");
        }
        // Исключаем пустые и относительные элементы PATH, чтобы случайно не запустить ./python3.
        var path = new ArrayList<String>();
        path.add(home.resolve("bin").toString());
        for (String part : System.getenv().getOrDefault("PATH", "/usr/bin:/bin").split(":")) {
            if (part.startsWith("/")) path.add(part);
        }
        Path python = path.stream().map(dir -> Path.of(dir, "python3"))
                .filter(p -> Files.isRegularFile(p) && Files.isExecutable(p)).findFirst()
                .orElseThrow(() -> failure("Установите Python 3.12+ для перевода Bukkit."));
        ProcessBuilder command = new ProcessBuilder(python.toString(), "-I", "-S", "-B", "-c", PREPARE,
                script.normalize().toString(), server.toString(), jar.toString())
                .directory(project.normalize().toFile()).inheritIO();
        var env = command.environment();
        env.put("JAVA_HOME", home.toString());
        env.put("PATH", String.join(":", path));
        env.put("MCSA_TRANSLATOR_JAVAC", compiler.toString());
        System.out.println("Подготовка Bukkit через Gradle и TeaVM. При первом запуске могут загружаться инструменты.");
        Process child;
        try {
            child = command.start();
        } catch (IOException e) {
            throw failure("Не удалось запустить Python 3.12+ для перевода Bukkit.");
        }
        Thread stop = new Thread(() -> {
            child.descendants().forEach(ProcessHandle::destroy);
            child.destroy();
        }, "mcsa-prepare-stop");
        Runtime.getRuntime().addShutdownHook(stop);
        try {
            return child.waitFor();
        } finally {
            if (child.isAlive()) stop.run();
            Runtime.getRuntime().removeShutdownHook(stop);
        }
    }

    private static boolean trustedFile(Path file) throws IOException {
        return Files.isRegularFile(file, NOFOLLOW_LINKS) && file.normalize().equals(file.toRealPath());
    }

    // Сам перевод выполняет штатный translate.py. Его Python уже имеет tomllib.
    // ATOMIC_MOVE в Java может затереть пустую папку, созданную после проверки.
    // Linux renameat2(RENAME_NOREPLACE) публикует результат без такого окна.
    private static final String PREPARE = """
            import ctypes, ipaddress, os, re, signal, stat, subprocess, sys, tarfile, tempfile
            from pathlib import Path
            if sys.version_info < (3, 11) or not hasattr(tarfile, "data_filter"):
                sys.exit("Для подготовки Bukkit нужен Python 3.12 или новее.")
            import tomllib
            script, server, jar = map(Path, sys.argv[1:])
            # pyenv может поставить свой каталог первым. Для Gradle и javac нужен JDK запуска.
            java_bin = str(Path(os.environ["JAVA_HOME"]) / "bin")
            paths = [p for p in os.get_exec_path() if p.startswith("/") and p != java_bin]
            os.environ["PATH"] = os.pathsep.join([java_bin, *paths])
            rename = getattr(ctypes.CDLL(None), "renameat2", None)
            if rename is None:
                sys.exit("В системе нет renameat2 для безопасной установки плагина.")

            def require(ok, message="Переводчик вернул неверный набор файлов. Плагин не установлен."):
                if not ok:
                    sys.exit(message)

            def regular(path, limit):
                info = path.lstat()
                require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and info.st_size <= limit)
                return info.st_size

            def check_names(name=None):
                names = {jar.name.lower()}
                if name:
                    names.update([name, name + ".jar"])
                for base in ("plugins", "modules", "mods"):
                    folder = server / base
                    try:
                        info = folder.lstat()
                    except FileNotFoundError:
                        continue
                    require(stat.S_ISDIR(info.st_mode), f"Нужна обычная папка {base}/ без ссылок.")
                    require(not any(p.name.lower() in names for p in folder.iterdir()),
                            f"В {base}/ уже есть одноимённый файл или папка. Замена отключена.")

            def valid_host(host):
                if not isinstance(host, str) or len(host) > 253 or "." not in host:
                    return False
                try:
                    ipaddress.ip_address(host)
                    return False
                except ValueError:
                    return all(re.fullmatch("[a-z0-9-]{1,63}", part)
                               and not part.startswith("-") and not part.endswith("-")
                               for part in host.split("."))

            def validate(stage):
                entries = list(stage.iterdir())
                require(len(entries) == 1)
                plugin = entries[0]
                name = plugin.name
                require(re.fullmatch("[a-z0-9_-]{1,32}", name) and stat.S_ISDIR(plugin.lstat().st_mode))
                require({p.name for p in plugin.iterdir()} == {"plugin.wasm", "plugin.toml", "data"})
                data = plugin / "data"
                require(stat.S_ISDIR(data.lstat().st_mode))
                for item in data.iterdir():
                    require(item.name == "config.yml")
                    regular(item, 4 << 20)
                manifest = plugin / "plugin.toml"
                regular(manifest, 1 << 20)
                with manifest.open("rb") as stream:
                    meta = tomllib.load(stream)
                deps, hosts = meta.get("dependencies", []), meta.get("network_hosts", [])
                require(meta.get("name") == name and isinstance(meta.get("version"), str)
                        and all(isinstance(meta.get(k, ""), str) for k in ("author", "description"))
                        and meta.get("api") in ("0.1", "0.1.0") and meta.get("main") == "plugin.wasm"
                        and isinstance(deps, list) and name not in deps
                        and all(isinstance(d, str) and re.fullmatch("[a-z0-9_-]{1,32}", d) for d in deps)
                        and isinstance(hosts, list) and len(hosts) <= 32 and all(map(valid_host, hosts)),
                        "Некорректный манифест plugin.toml. Плагин не установлен.")
                wasm = plugin / "plugin.wasm"
                require(8 < regular(wasm, 64 << 20))
                with wasm.open("rb") as stream:
                    require(stream.read(8) == bytes.fromhex("0061736d0d000100"), "Ожидался компонент WASM.")
                return name

            def prepare():
                check_names()
                with tempfile.TemporaryDirectory(prefix=".mcsa-bukkit-", dir=server) as tmp:
                    result = subprocess.run([sys.executable, "-E", "-s", "-S", "-B", script,
                                             "--output", tmp, "--", jar])
                    if result.returncode:
                        sys.exit("Перевод Bukkit не удался. Плагин не установлен.")
                    stage = Path(tmp)
                    require(stat.S_ISDIR(stage.lstat().st_mode))
                    name = validate(stage)
                    check_names(name)
                    dest = server / "plugins"
                    dest.mkdir(exist_ok=True)
                    flags = os.O_DIRECTORY | os.O_NOFOLLOW
                    src_fd = os.open(stage, flags)
                    dst_fd = os.open(dest, flags)
                    try:
                        key = name.encode("ascii")
                        require(rename(src_fd, key, dst_fd, key, 1) == 0,
                                "Не удалось установить плагин без замены. Проверьте имя и файловую систему.")
                    finally:
                        os.close(dst_fd)
                        os.close(src_fd)
                print(f"Установлен plugins/{name}/. Для запуска через родное ядро Java больше не нужна.")

            signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
            try:
                prepare()
            except (OSError, ValueError):
                sys.exit("Не удалось проверить и установить плагин. Проверьте файлы и права на папки.")
            """;
}
