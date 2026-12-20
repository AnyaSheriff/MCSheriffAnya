package ru.sheriffanya.launcher;

import java.io.*;
import java.lang.reflect.Method;
import java.net.*;
import java.nio.ByteBuffer;
import java.nio.CharBuffer;
import java.nio.channels.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.nio.file.attribute.BasicFileAttributeView;
import java.nio.file.attribute.BasicFileAttributes;
import java.nio.file.attribute.PosixFilePermissions;
import java.security.DigestInputStream;
import java.security.MessageDigest;
import java.util.*;
import java.util.concurrent.ScheduledThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.function.BiFunction;

import static java.nio.file.LinkOption.NOFOLLOW_LINKS;

/** Доверенные плагины выполняются с правами сервера. Каждый получает свой загрузчик в этой JVM. */
final class JvmBridge implements AutoCloseable {
    private static final String SOCKET = "MCSA_JVM_SOCKET";
    private static final int CLIENT_LIMIT = 65;
    private static final int JAR_LIMIT = 16 * 1024 * 1024;
    private static final int FRAME_LIMIT = 1024 * 1024;
    private static final int FIELD_LIMIT = 256 * 1024;
    private static final int COUNT_LIMIT = 8192;

    private ServerSocketChannel listener;
    private Path directory;
    // До проверки имени файл для этого соединения ещё не нужен.
    private final Map<SocketChannel, Path> clients = new HashMap<>();
    private final ScheduledThreadPoolExecutor deadlines = new ScheduledThreadPoolExecutor(1, action -> {
        Thread thread = new Thread(action, "mcsa-jvm-deadlines");
        thread.setDaemon(true);
        return thread;
    });

    JvmBridge() {
        deadlines.setRemoveOnCancelPolicy(true);
    }

    synchronized void prepare(ProcessBuilder builder, Path cwd, String[] args) {
        builder.environment().remove(SOCKET);
        if (args.length != 0 && !(args.length == 1 && (args[0].equals("nogui") || args[0].equals("--nogui")))) {
            return;
        }

        Set<String> allowed;
        try {
            allowed = selection(Launcher.readOptional(cwd.resolve("config/mcsa.properties")));
        } catch (IOException | RuntimeException failure) {
            System.err.println("Плагины JVM отключены. Проверьте jvm-plugins и jar-runtime в config/mcsa.properties.");
            return;
        }
        if (allowed.isEmpty()) return;
        try {
            // Адрес UNIX ограничен по длине. Папка сервера может быть глубоко вложена.
            directory = privateDirectory(Path.of("/tmp"));
            Path address = directory.resolve("socket");
            listener = ServerSocketChannel.open(StandardProtocolFamily.UNIX);
            listener.bind(UnixDomainSocketAddress.of(address));
            daemon("mcsa-jvm-listener", () -> accept(cwd, allowed));
            builder.environment().put(SOCKET, address.toString());
            System.err.println("Включены доверенные плагины JVM. У них есть все права процесса сервера.");
        } catch (IOException | RuntimeException failure) {
            close();
            builder.environment().remove(SOCKET);
            System.err.println("Плагины JVM отключены. Не удалось открыть локальный сокет UNIX.");
        }
    }

    private static Path privateDirectory(Path parent) throws IOException {
        return Files.createTempDirectory(parent, "mcsa-",
                PosixFilePermissions.asFileAttribute(PosixFilePermissions.fromString("rwx------")));
    }

    // Формат ядра без экранирования Java. При повторе ключа нельзя выбирать более широкое разрешение.
    private static Set<String> selection(String text) throws IOException {
        Map<String, String> settings = new HashMap<>();
        if (text.startsWith("\ufeff")) text = text.substring(1);
        for (String line : text.split("\n")) {
            int equals = line.indexOf('=');
            String key = (equals < 0 ? line : line.substring(0, equals)).strip();
            if (!key.equals("jvm-plugins") && !key.equals("jar-runtime")) continue;
            require(equals >= 0 && settings.put(key, line.substring(equals + 1).strip()) == null);
        }
        String list = settings.getOrDefault("jvm-plugins", "");
        String runtime = settings.getOrDefault("jar-runtime", "true");
        if (list.isEmpty() || runtime.equals("false")) return Set.of();
        require(runtime.equals("true"));
        if (list.equals("*")) return Set.of("*");
        Set<String> names = new HashSet<>();
        for (String item : list.split(",", -1)) {
            String name = item.strip();
            require(validName(name) && names.add(name));
        }
        return Set.copyOf(names);
    }

    private static boolean validName(String name) {
        return name.length() > 4 && name.endsWith(".jar") && name.equals(name.strip())
                && !name.contains("/") && !name.contains("\\") && !name.contains(":")
                && !name.contains("*") && !name.contains(",") && name.codePoints().noneMatch(Character::isISOControl);
    }

    private static void daemon(String name, Runnable work) {
        Thread thread = new Thread(work, name);
        thread.setDaemon(true);
        thread.start();
    }

    private void accept(Path cwd, Set<String> allowed) {
        try {
            while (listener.isOpen()) {
                SocketChannel client = listener.accept();
                synchronized (this) {
                    if (!listener.isOpen() || clients.size() >= CLIENT_LIMIT) {
                        client.close();
                        continue;
                    }
                    clients.put(client, null);
                    daemon("mcsa-jvm-plugin", () -> serve(client, cwd, allowed));
                }
            }
        } catch (IOException | RuntimeException failure) {
            if (listener.isOpen()) {
                System.err.println("Сокет UNIX плагинов JVM перестал принимать соединения.");
                close();
            }
        }
    }

    private void serve(SocketChannel client, Path cwd, Set<String> allowed) {
        try (client) {
            Wire wire = new Wire(client);
            try {
                String[] open = wire.receive();
                require(open.length >= 8 && (open.length - 8) % 6 == 0
                        && open[0].equals("MCSA-JVM-1") && open[3].equals("enable")
                        && validName(open[1]) && (allowed.contains("*") || allowed.contains(open[1]))
                        && open[2].matches("[0-9a-f]{64}"));
                Path copy = reserve(client, open[1]);
                snapshot(cwd, copy, open[2]);
                runPlugin(copy, wire, Arrays.copyOfRange(open, 3, open.length));
            } catch (Exception | LinkageError failure) {
                wire.send(new String[]{diagnostic(failure)}, "err");
            }
        } catch (IOException disconnected) {
            // Ядро закрыло соединение. Повторный запуск требует нового enable.
        } finally {
            release(client);
        }
    }

    private synchronized Path reserve(SocketChannel client, String name) throws IOException {
        require(clients.containsKey(client));
        Path filename = Path.of(name);
        Path copy = privateDirectory(directory).resolve(filename);
        clients.put(client, copy);
        return Files.createFile(copy, PosixFilePermissions.asFileAttribute(PosixFilePermissions.fromString("rw-------")));
    }

    // Открываем оба пути относительно дескрипторов без перехода по ссылкам.
    // После проверки SHA загрузчик видит только частную копию с исходным именем.
    private static void snapshot(Path cwd, Path copy, String digest) throws Exception {
        Path name = copy.getFileName();
        Path plugins = Path.of("plugins");
        MessageDigest sha = MessageDigest.getInstance("SHA-256");
        try (DirectoryStream<Path> entries = Files.newDirectoryStream(cwd)) {
            if (!(entries instanceof SecureDirectoryStream<Path> root)) throw new IOException();
            try (SecureDirectoryStream<Path> dir = root.newDirectoryStream(plugins, NOFOLLOW_LINKS)) {
                BasicFileAttributes file = dir.getFileAttributeView(name, BasicFileAttributeView.class,
                        NOFOLLOW_LINKS).readAttributes();
                require(file.isRegularFile() && file.size() > 0 && file.size() <= JAR_LIMIT
                        && Integer.valueOf(1).equals(Files.getAttribute(cwd.resolve(plugins).resolve(name),
                                "unix:nlink", NOFOLLOW_LINKS)));
                try (InputStream input = new DigestInputStream(Channels.newInputStream(
                        dir.newByteChannel(name, Set.of(StandardOpenOption.READ, NOFOLLOW_LINKS))), sha);
                        OutputStream output = Files.newOutputStream(copy, StandardOpenOption.WRITE, NOFOLLOW_LINKS)) {
                    require(Launcher.copyLimited(input, output, JAR_LIMIT) == file.size());
                }
            }
        }
        if (!HexFormat.of().formatHex(sha.digest()).equals(digest)) throw new java.security.DigestException();
    }

    // Те же пределы, что и у Rust. Прерывание помогает при sleep/wait, но
    // не останавливает произвольный код, который игнорирует interrupt().
    private String[] invoke(Method handle, String[] request, BiFunction<Integer, String[], String[]> host)
            throws ReflectiveOperationException {
        Thread owner = Thread.currentThread();
        var active = new AtomicBoolean(true);
        var deadline = deadlines.schedule(() -> {
            if (active.getAndSet(false)) owner.interrupt();
        }, "enable".equals(request[0]) ? 15 : 3, TimeUnit.SECONDS);
        try {
            return (String[]) handle.invoke(null, request, host);
        } finally {
            active.set(false);
            deadline.cancel(false);
        }
    }

    private void runPlugin(Path copy, Wire wire, String[] request) throws Exception {
        URL server = JvmBridge.class.getProtectionDomain().getCodeSource().getLocation();
        require(server.getProtocol().equals("file"));
        URL[] urls = {server, copy.toUri().toURL()};
        String[] reply;
        try (URLClassLoader loader = new URLClassLoader(urls, ClassLoader.getPlatformClassLoader())) {
            Class<?> type = Class.forName("ru.mcsa.bukkit.JvmPlugin", false, loader);
            require(type.getProtectionDomain().getCodeSource().getLocation().equals(server));
            Method handle = type.getMethod("handle", String[].class, BiFunction.class);
            BiFunction<Integer, String[], String[]> host = wire::call;
            boolean enabled = false;
            try {
                while (true) {
                    boolean disabling = request[0].equals("disable");
                    if (disabling) enabled = false;
                    reply = invoke(handle, request, host);
                    if (request[0].equals("enable")) enabled = true;
                    require(!wire.broken);
                    if (disabling) break;
                    wire.send(reply, "ok");
                    request = wire.receive();
                    require(switch (request[0]) {
                        case "command", "complete", "event", "paper" -> true;
                        case "task" -> request.length == 2;
                        case "disable" -> request.length == 1;
                        default -> false;
                    });
                }
            } catch (Exception | LinkageError failure) {
                if (enabled) {
                    // После сбоя соединения или обработчика можно закрыть локальные
                    // ресурсы. Игровые запросы уже не принадлежат рабочему вызову.
                    Thread.interrupted();
                    try {
                        invoke(handle, new String[]{"disable"}, (op, args) -> {
                            throw new IllegalStateException("Соединение плагина с ядром закрыто");
                        });
                    } catch (Exception | LinkageError cleanup) {
                        failure.addSuppressed(cleanup);
                    }
                }
                throw failure;
            }
        }
        wire.send(reply, "ok");
    }

    private static void require(boolean valid) throws ProtocolException {
        if (!valid) throw new ProtocolException();
    }

    /** Один поток обслуживает и запросы ядра, и вложенные вызовы из обработчика плагина. */
    private static final class Wire {
        private final DataInputStream input;
        private final DataOutputStream output;
        private boolean broken;

        Wire(SocketChannel client) {
            input = new DataInputStream(Channels.newInputStream(client));
            output = new DataOutputStream(new BufferedOutputStream(Channels.newOutputStream(client)));
        }

        String[] receive() throws IOException {
            int size = input.readInt();
            require(size >= 4 && size <= FRAME_LIMIT);
            byte[] data = new byte[size];
            input.readFully(data);
            ByteBuffer frame = ByteBuffer.wrap(data);
            int count = frame.getInt();
            require(count >= 1 && count <= COUNT_LIMIT && count <= frame.remaining() / 4);
            String[] fields = new String[count];
            var decoder = StandardCharsets.UTF_8.newDecoder();
            for (int i = 0; i < count; i++) {
                require(frame.remaining() >= 4);
                int length = frame.getInt();
                require(length >= 0 && length <= FIELD_LIMIT && length <= frame.remaining());
                fields[i] = decoder.decode(frame.slice(frame.position(), length)).toString();
                frame.position(frame.position() + length);
            }
            require(!frame.hasRemaining());
            return fields;
        }

        void send(String[] fields, String... prefix) throws IOException {
            require(fields != null && fields.length <= COUNT_LIMIT - prefix.length);
            int count = prefix.length + fields.length;
            require(count > 0);
            int size = 4 + 4 * count;
            byte[][] encoded = new byte[count][];
            var encoder = StandardCharsets.UTF_8.newEncoder();
            // До первого байта проверяем весь ответ. При ошибке ещё можно отправить err.
            for (int i = 0; i < count; i++) {
                String field = i < prefix.length ? prefix[i] : fields[i - prefix.length];
                require(field != null && field.length() <= FIELD_LIMIT);
                ByteBuffer bytes = encoder.encode(CharBuffer.wrap(field));
                require(bytes.remaining() <= FIELD_LIMIT && bytes.remaining() <= FRAME_LIMIT - size);
                size += bytes.remaining();
                encoded[i] = new byte[bytes.remaining()];
                bytes.get(encoded[i]);
            }
            output.writeInt(size);
            output.writeInt(count);
            for (byte[] bytes : encoded) {
                output.writeInt(bytes.length);
                output.write(bytes);
            }
            output.flush();
        }

        String[] call(Integer number, String[] args) {
            try {
                require(!broken);
                send(args, "call", number.toString());
                String[] reply = receive();
                if (reply[0].equals("err") && reply.length == 2) throw new IllegalStateException(reply[1]);
                require(reply[0].equals("ok"));
                return Arrays.copyOfRange(reply, 1, reply.length);
            } catch (IOException failure) {
                // Плагин может поймать исключение. После повреждения кадра продолжать нельзя.
                broken = true;
                throw new UncheckedIOException(failure);
            }
        }
    }

    private static boolean symbol(String name) {
        return name != null && name.length() <= 160 && name.matches("[A-Za-z0-9_$]+(?:[./][A-Za-z0-9_$]+)*");
    }

    // Не выводим чужие сообщения исключений, пути и аргументы команд.
    private static String diagnostic(Throwable error) {
        for (int i = 0; i < 8 && error.getCause() != null; i++) error = error.getCause();
        String type = error.getClass().getName();
        String result = symbol(type) ? type : "Ошибка JVM";
        if (error instanceof ClassNotFoundException || error instanceof NoClassDefFoundError) {
            String missing = error.getMessage();
            if (symbol(missing)) result += " " + missing;
        }
        if (error instanceof NoSuchMethodError || error instanceof NoSuchFieldError) {
            // От сигнатуры оставляем только имя метода или поля публичного API.
            String message = error.getMessage();
            if (message != null && message.length() < 1024) {
                var member = java.util.regex.Pattern.compile(
                        "(?:org[.]bukkit|net[.]kyori|ru[.]mcsa)[.][A-Za-z0-9_$.]+").matcher(message);
                String missing = null;
                while (member.find()) {
                    missing = member.group();
                    if (member.end() < message.length() && message.charAt(member.end()) == '(') break;
                }
                if (symbol(missing)) result += " " + missing;
            }
        }
        if (error instanceof UnsupportedOperationException && error.getMessage() != null
                && error.getMessage().startsWith("JVM не поддерживает событие ")) {
            String missing = error.getMessage().substring("JVM не поддерживает событие ".length()).split(" ", 2)[0];
            if (symbol(missing)) result += " " + missing;
        }
        for (StackTraceElement frame : error.getStackTrace()) {
            String owner = frame.getClassName();
            if (owner.startsWith("java.") || owner.startsWith("javax.") || owner.startsWith("sun.")
                    || owner.startsWith("jdk.") || owner.startsWith("com.sun.")) continue;
            String method = frame.getMethodName();
            if (owner.equals(JvmBridge.class.getName()) && method.equals("require")) continue;
            if (symbol(owner) && (symbol(method) || method.equals("<init>") || method.equals("<clinit>"))) {
                result += " в " + owner + "." + method;
                break;
            }
        }
        return result;
    }

    private synchronized void release(SocketChannel client) {
        Path copy = clients.remove(client);
        if (copy != null) {
            remove(copy);
            remove(copy.getParent());
        }
    }

    @Override public synchronized void close() {
        deadlines.shutdown();
        if (directory == null) return;
        if (listener != null) closeChannel(listener);
        for (SocketChannel client : List.copyOf(clients.keySet())) {
            closeChannel(client);
            release(client);
        }
        remove(directory.resolve("socket"));
        remove(directory);
        directory = null;
    }

    private static void closeChannel(Channel channel) {
        try {
            channel.close();
        } catch (IOException failure) {
            System.err.println("Не удалось закрыть сокет плагина JVM.");
        }
    }

    private static void remove(Path path) {
        try {
            Files.deleteIfExists(path);
        } catch (IOException failure) {
            System.err.println("Не удалось удалить временный файл плагина JVM.");
        }
    }
}
