package ru.mcsa.bukkit;

import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.file.CopyOption;
import java.nio.file.FileAlreadyExistsException;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.nio.file.StandardOpenOption;
import java.util.ArrayList;
import java.util.List;
import java.util.Objects;
import java.util.function.BiFunction;
import org.bukkit.entity.Player;

/** Один загрузчик классов на доверенный плагин. Игровые вызовы доступны только в потоке ядра. */
public final class Host {
    private static final ThreadLocal<BiFunction<Integer, String[], String[]>> current = new ThreadLocal<>();
    private static final String[] EMPTY = new String[0];
    private static Path directory;

    private Host() {}

    static void enter(BiFunction<Integer, String[], String[]> host) {
        if (current.get() != null) throw new IllegalStateException("Повторный вход в обработчик JVM");
        current.set(Objects.requireNonNull(host));
    }

    static void leave() {
        current.remove();
    }

    static void initialize(String name) throws IOException {
        if (name.isBlank() || name.equals(".") || name.equals("..") || name.contains("/")
                || name.contains("\\") || name.contains(":")) {
            throw new IllegalArgumentException("Недопустимое имя папки плагина");
        }
        directory = Files.createDirectories(Path.of("plugins", name));
    }

    public static File dataFolder() {
        if (directory == null) throw new IllegalStateException("Папка плагина ещё не задана");
        return directory.toFile();
    }

    public static String dataPath(File file) {
        Path root = dataFolder().toPath().toAbsolutePath().normalize();
        Path path = file.toPath().toAbsolutePath().normalize();
        if (root.equals(path) || !path.startsWith(root)) {
            throw new IllegalArgumentException("Укажите файл внутри папки плагина");
        }
        return root.relativize(path).toString();
    }

    // Эти пути соответствуют API конфигурации SDK. В доверенном режиме java.io доступен напрямую.
    private static Path resolve(String name) {
        Path root = dataFolder().toPath();
        Path path = root.resolve(name).normalize();
        if (root.equals(path) || !path.startsWith(root)) {
            throw new IllegalArgumentException("Недопустимый путь к файлу плагина");
        }
        return path;
    }

    public static InputStream resource(String path) {
        String name = path.replace('\\', '/');
        resolve(name);
        return Host.class.getClassLoader().getResourceAsStream(name);
    }

    public static void saveResource(String path, boolean replace) {
        String name = path.replace('\\', '/');
        Path file = resolve(name);
        try (InputStream stream = resource(name)) {
            if (stream == null) throw new IllegalArgumentException("Ресурс отсутствует: " + name);
            Files.createDirectories(file.getParent());
            try {
                Files.copy(stream, file, options(replace));
            } catch (FileAlreadyExistsException exists) {
                if (replace) throw exists;
            }
        } catch (IOException failure) {
            throw new IllegalStateException("Не удалось сохранить ресурс плагина", failure);
        }
    }

    private static CopyOption[] options(boolean replace) {
        return replace ? new CopyOption[]{StandardCopyOption.REPLACE_EXISTING} : new CopyOption[0];
    }

    private static String[] storage(int op, String[] args) throws IOException {
        Path path = resolve(args[0]);
        switch (op) {
            case 8 -> {
                try {
                    String value = Files.readString(path);
                    if (value.indexOf('\0') >= 0) throw new IOException("Нулевой символ в текстовом файле");
                    return new String[]{value};
                } catch (NoSuchFileException missing) {
                    return new String[]{""};
                }
            }
            case 9 -> {
                Files.createDirectories(path.getParent());
                Files.writeString(path, args[1]);
            }
            case 26 -> {
                Files.createDirectories(path.getParent());
                try {
                    Files.writeString(path, args[1], StandardOpenOption.CREATE_NEW);
                } catch (FileAlreadyExistsException exists) {
                    // saveDefaultConfig сохраняет уже настроенный файл без изменений.
                    if (!Files.isRegularFile(path)) throw exists;
                }
            }
            case 34 -> { return new String[]{Files.isRegularFile(path) ? "1" : "0"}; }
            case 35 -> { return new String[]{Files.deleteIfExists(path) ? "1" : "0"}; }
            case 36 -> {
                Path target = resolve(args[1]);
                Files.createDirectories(target.getParent());
                CopyOption[] options = options(Boolean.parseBoolean(args[2]));
                if (Boolean.parseBoolean(args[3])) Files.move(path, target, options);
                else Files.copy(path, target, options);
            }
            default -> throw new IllegalStateException("Неизвестная операция с файлом");
        }
        return EMPTY;
    }

    public static String[] call(int op, String... args) {
        BiFunction<Integer, String[], String[]> host = current.get();
        if (host == null) throw new IllegalStateException("Вызов ядра вне обработчика JVM");
        for (String arg : args) {
            if (arg.indexOf('\0') >= 0) throw new IllegalArgumentException("Нулевой символ запрещён");
        }
        BlockReads.hostCall(op);
        if (op == 8 || op == 9 || op == 26 || op == 34 || op == 35 || op == 36) {
            try {
                return storage(op, args);
            } catch (IOException failure) {
                throw new IllegalStateException("Ошибка работы с файлом плагина", failure);
            }
        }
        String[] result = host.apply(op, args);
        if (result == null) throw new IllegalStateException("Ядро не поддерживает операцию " + op);
        if (result.length > 0 && "!".equals(result[0])) {
            throw new IllegalStateException(result.length > 1 ? result[1] : "Ошибка ядра");
        }
        return result;
    }

    public static String text(int op, String... args) {
        String[] result = call(op, args);
        return result.length == 0 ? "" : result[0];
    }

    public static boolean yes(int op, String... args) {
        return "1".equals(text(op, args));
    }

    public static Player player(String[] args, int index) {
        return new RemotePlayer(args, index);
    }

    public static String[] split(String text) {
        List<String> fields = new ArrayList<>();
        int start = 0;
        for (int i = 0; i < text.length(); i++) {
            if (text.charAt(i) == '\0') {
                fields.add(text.substring(start, i));
                start = i + 1;
            }
        }
        return fields.toArray(String[]::new);
    }
}
