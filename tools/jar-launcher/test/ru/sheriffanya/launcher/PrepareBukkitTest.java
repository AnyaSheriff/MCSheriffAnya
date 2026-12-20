package ru.sheriffanya.launcher;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Comparator;
import java.util.List;

/** Только отказы команды на Linux x86_64. Нужны JDK и Python, без сети, Gradle и настоящих плагинов. */
public final class PrepareBukkitTest {
    private static int checks;

    private PrepareBukkitTest() {}

    public static void main(String[] args) throws Exception {
        Path tmp = Files.createTempDirectory("mcsa-prepare-test-").toRealPath();
        try {
            Path server = Files.createDirectory(tmp.resolve("сервер с пробелами"));
            Path project = Files.createDirectory(tmp.resolve("тест проекта"));
            Path input = Files.writeString(tmp.resolve("input one.jar"), "только проверка пути");
            rejects(server, "Использование", "--prepare-bukkit");
            rejects(server, "Использование", "--prepare-bukkit", "x", "y", "z");
            rejects(server, "доверенную", "--prepare-bukkit", input.toString(), "");
            rejects(server, "исходников", "--prepare-bukkit", input.toString(), project.toString());
            for (String base : List.of("plugins", "mods")) {
                Path folder = Files.createDirectory(server.resolve(base));
                Path file = Files.createFile(folder.resolve("one.JAR"));
                rejects(server, "непустой", "--prepare-bukkit", file.toString(), project.toString());
                Files.writeString(file, "проверка пути");
                rejects(server, "вне plugins/", "--prepare-bukkit", base + "/one.JAR", project.toString());
                Files.delete(file);
            }
            Path link = Files.createSymbolicLink(tmp.resolve("link.jar"), input);
            rejects(server, "без ссылок", "--prepare-bukkit", link.toString(), project.toString());
            Path alias = Files.createLink(tmp.resolve("alias.jar"), input);
            rejects(server, "без ссылок", "--prepare-bukkit", input.toString(), project.toString());
            Files.delete(alias);
            Path symlink = Files.createSymbolicLink(server.resolve("incoming"), tmp);
            rejects(server, "без ссылок", "--prepare-bukkit",
                    symlink.resolve(input.getFileName()).toString(), project.toString());

            // Собственная заглушка выдаёт только ошибочные результаты, не читает JAR и не создаёт WASM.
            Path script = project.resolve("tools/plugin-translator/translate.py");
            Files.createDirectories(script.getParent());
            Files.createDirectories(project.resolve("wit"));
            Files.createFile(project.resolve("wit/mcsa-api.wit"));
            Files.createDirectories(project.resolve("android"));
            Path wrapper = Files.createFile(project.resolve("android/gradlew"));
            if (!wrapper.toFile().setExecutable(true)) throw new AssertionError("Права на временный файл");
            Files.writeString(script, """
                    import os, sys
                    from pathlib import Path
                    if Path(os.environ["PATH"].split(os.pathsep)[0]) != Path(os.environ["JAVA_HOME"]) / "bin":
                        sys.exit("JDK текущего процесса отсутствует в начале PATH")
                    Path("called").touch()
                    out = Path(sys.argv[2])
                    case = Path("case").read_text()
                    if case == "refusal":
                        sys.exit(2)
                    if case == "alias":
                        (out / "valid").symlink_to(Path.cwd())
                    if case == "many":
                        (out / "first").mkdir()
                        (out / "second").mkdir()
                    if case == "partial":
                        (out / "valid").mkdir()
                        (out / "valid/plugin.toml").write_text("name = 'valid'")
                    """);
            Path duplicate = Files.writeString(server.resolve("mods/INPUT ONE.JAR"), "сохранить");
            refuseInstall(server, project, input, "refusal", false);
            if (!Files.readString(duplicate).equals("сохранить")) throw new AssertionError("Файл заменён");
            Files.delete(duplicate);
            Path modules = Files.createSymbolicLink(server.resolve("modules"), project);
            refuseInstall(server, project, input, "refusal", false);
            Files.delete(modules);
            for (String mode : List.of("refusal", "alias", "many", "partial")) {
                refuseInstall(server, project, input, mode, true);
            }
            System.out.println("Проверено отказов: " + checks);
        } finally {
            try (var files = Files.walk(tmp)) {
                for (Path path : files.sorted(Comparator.reverseOrder()).toList()) Files.delete(path);
            }
        }
    }

    private static void rejects(Path server, String expected, String... args) throws Exception {
        try {
            PrepareBukkit.run(server, args);
            throw new AssertionError("Ожидался отказ: " + expected);
        } catch (Launcher.LauncherFailure e) {
            if (!e.getMessage().contains(expected)) throw new AssertionError("Другая причина отказа", e);
            checks++;
        }
    }

    private static void refuseInstall(Path server, Path project, Path input, String mode, boolean called)
            throws Exception {
        Path marker = project.resolve("called");
        Files.deleteIfExists(marker);
        Files.writeString(project.resolve("case"), mode);
        int status = PrepareBukkit.run(server, new String[]{"--prepare-bukkit", input.toString(), project.toString()});
        try (var entries = Files.list(server); var plugins = Files.list(server.resolve("plugins"))) {
            if (status == 0) throw new AssertionError("Ошибка не замечена: " + mode);
            if (Files.exists(marker) != called) throw new AssertionError("Вызов переводчика: " + mode);
            if (plugins.findAny().isPresent()) throw new AssertionError("Частичная установка: " + mode);
            if (entries.anyMatch(p -> p.getFileName().toString().startsWith(".mcsa-bukkit-"))) {
                throw new AssertionError("Осталась временная папка: " + mode);
            }
        }
        checks++;
    }
}
