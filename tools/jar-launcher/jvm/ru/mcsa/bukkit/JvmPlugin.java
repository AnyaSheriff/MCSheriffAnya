package ru.mcsa.bukkit;

import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.UUID;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.function.BiFunction;
import org.bukkit.Bukkit;
import org.bukkit.command.CommandSender;
import org.bukkit.command.PluginCommand;
import org.bukkit.event.Listener;
import org.bukkit.plugin.java.JavaPlugin;

/**
 * Загрузчик запускает handle сначала с enable, затем с command, complete, task или event.
 * После disable требуется новый загрузчик. В его пути server.jar стоит перед файлом плагина.
 * Через границу загрузчика передаются только типы JDK.
 */
public final class JvmPlugin {
    private static final String[] EMPTY = new String[0];
    private static final AtomicBoolean busy = new AtomicBoolean();
    private static boolean started;

    private JvmPlugin() {}

    public static String[] handle(String[] a, BiFunction<Integer, String[], String[]> host) throws Exception {
        if (!busy.compareAndSet(false, true)) throw new IllegalStateException("Обработчик JVM уже занят");
        Thread thread = Thread.currentThread();
        try {
            Host.enter(host);
            ClassLoader previous = thread.getContextClassLoader();
            thread.setContextClassLoader(JvmPlugin.class.getClassLoader());
            try {
                RuntimeState.callbackEpoch++;
                if (a.length == 0) throw new IllegalArgumentException("Пустой запрос JVM");
                if ("enable".equals(a[0])) return enable(a);
                JavaPlugin plugin = RuntimeState.plugin;
                if (plugin == null || !plugin.isEnabled()) throw new IllegalStateException("Плагин не включён");
                long version = RuntimeState.listenerVersion;
                String[] result = switch (a[0]) {
                    case "disable" -> {
                        if (a.length != 1) throw new IllegalArgumentException("Неверный запрос отключения");
                        shutdown(plugin);
                        yield EMPTY;
                    }
                    case "task" -> {
                        if (a.length != 2) throw new IllegalArgumentException("Нужен номер задачи");
                        RuntimeState.scheduler.fire(Integer.parseInt(a[1]));
                        yield EMPTY;
                    }
                    case "command", "complete" -> command(plugin, a);
                    case "event" -> JvmEvents.fire(a);
                    case "paper" -> JvmChat.handle(a);
                    default -> throw new IllegalArgumentException("Неизвестный запрос JVM");
                };
                if (version != RuntimeState.listenerVersion && !"disable".equals(a[0])) {
                    Host.call(65000, JvmEvents.subscriptions());
                }
                return result;
            } finally {
                thread.setContextClassLoader(previous);
            }
        } finally {
            Host.leave();
            busy.set(false);
        }
    }

    private static String[] enable(String[] a) throws Exception {
        if (started) throw new IllegalStateException("Для повторного запуска нужен новый загрузчик плагина");
        if (a.length < 5 || (a.length - 5) % 6 != 0) {
            throw new IllegalArgumentException("Неполное описание плагина или команды");
        }
        started = true;
        Host.initialize(a[1]);
        Permissions.external = (name, op, assigned) -> Host.yes(65001, name, op ? "1" : "0", assigned ? "1" : "0");
        RuntimeState.defaultConfig = defaultConfig();
        RuntimeState.dispatcher = JvmEvents::dispatch;
        Class<? extends JavaPlugin> main = Class.forName(a[3], false, JvmPlugin.class.getClassLoader())
                .asSubclass(JavaPlugin.class);
        JavaPlugin plugin = main.getDeclaredConstructor().newInstance();
        RuntimeState.plugin = plugin;
        plugin.setDescription(a[1], a[2], a[3]);
        plugin.getDescription().mcsaDescription(a[4].isEmpty() ? null : a[4]);
        plugin.initialize(a[1]);
        plugin.mcsaEnabled(false);
        try {
            // Основные имена приходят раньше псевдонимов. У всех имён один исполнитель.
            for (int i = 5; i < a.length; i += 6) {
                String name = Permissions.key(a[i]);
                String primary = Permissions.key(a[i + 1]);
                if (name.isBlank() || plugin.getCommand(name) != null) {
                    throw new IllegalArgumentException("Пустое или повторное имя команды");
                }
                if (primary.isEmpty() || primary.equals(name)) {
                    plugin.declareCommand(name, a[i + 2], a[i + 3], Integer.parseInt(a[i + 4]));
                    PluginCommand command = plugin.getCommand(name);
                    if (!a[i + 5].isEmpty()) command.setPermission(a[i + 5]);
                } else {
                    if (plugin.getCommand(primary) == null) {
                        throw new IllegalArgumentException("У псевдонима отсутствует основная команда");
                    }
                    plugin.declareAlias(name, primary, a[i + 2], a[i + 3]);
                }
            }
            plugin.onLoad();
            plugin.mcsaEnabled(true);
            plugin.onEnable();
            return JvmEvents.subscriptions();
        } catch (Throwable failure) {
            try {
                shutdown(plugin);
            } catch (Throwable cleanup) {
                if (cleanup != failure) failure.addSuppressed(cleanup);
            }
            throw failure;
        }
    }

    private static String defaultConfig() throws IOException {
        try (InputStream stream = Host.resource("config.yml")) {
            if (stream == null) return "";
            int limit = 4 * 1024 * 1024;
            byte[] data = stream.readNBytes(limit + 1);
            if (data.length > limit) throw new IOException("Слишком большая конфигурация плагина");
            String text = Strings.fromUtf8(data);
            if (text.indexOf('\0') >= 0) throw new IOException("Нулевой символ в конфигурации плагина");
            return text;
        }
    }

    private static void shutdown(JavaPlugin plugin) throws Exception {
        boolean enabled = plugin.isEnabled();
        plugin.mcsaEnabled(false);
        // Ошибка onDisable не должна оставлять задачи или мешать сохранению данных сущностей.
        Throwable failure = null;
        for (Runnable action : List.<Runnable>of(
                () -> { if (enabled) plugin.onDisable(); },
                () -> RuntimeState.scheduler.cancelTasks(plugin),
                EntityDataStore::flush)) {
            try {
                action.run();
            } catch (Throwable error) {
                // Плагин на другом языке JVM может бросить даже проверяемое исключение.
                if (failure == null) failure = error;
                else if (failure != error) failure.addSuppressed(error);
            }
        }
        for (Listener listener : RuntimeState.registeredListeners()) RuntimeState.unregister(listener);
        RuntimeState.plugin = null;
        RuntimeState.dispatcher = null;
        if (failure instanceof Exception error) throw error;
        if (failure instanceof Error error) throw error;
        if (failure != null) throw new IllegalStateException(failure);
    }

    private static String[] command(JavaPlugin plugin, String[] a) {
        if (a.length < 5) throw new IllegalArgumentException("Неполный запрос команды");
        boolean complete = "complete".equals(a[0]);
        CommandSender sender = switch (a[1]) {
            case "0" -> Bukkit.getPlayer(UUID.fromString(a[2]));
            case "1" -> Bukkit.getConsoleSender();
            case "2" -> new BlockSender(a[3]);
            default -> throw new IllegalArgumentException("Неизвестный отправитель команды");
        };
        String label = a[4];
        PluginCommand command = plugin.getCommand(label);
        if (command == null || sender == null) return new String[]{complete ? "default" : "0"};
        String[] args = Arrays.copyOfRange(a, 5, a.length);
        if (!complete) {
            RuntimeState.commandSender = sender;
            try {
                return new String[]{command.execute(sender, label, args) ? "1" : "0"};
            } finally {
                RuntimeState.commandSender = null;
            }
        }
        try {
            List<String> options = command.tabComplete(sender, label, args);
            if (options == null) return new String[]{"default"};
            // Те же пределы, что у mcsa_jar::valid_completion_parts. Длинный ответ
            // обрезаем до отправки и не выгружаем плагин из-за одной подсказки.
            List<String> result = new ArrayList<>();
            result.add("list");
            int remaining = 32 * 1024;
            int checked = 0;
            for (String item : options) {
                if (checked++ >= 256 || remaining == 0) break;
                if (item == null || item.length() > 4096 || item.chars().anyMatch(Character::isISOControl)) continue;
                int bytes = item.getBytes(StandardCharsets.UTF_8).length;
                if (bytes > 4096 || bytes > remaining) continue;
                result.add(item);
                remaining -= bytes;
            }
            return result.toArray(String[]::new);
        } catch (RuntimeException | LinkageError failure) {
            // Отказ обработчика Tab не должен выгружать рабочие команды.
            System.err.println("Ошибка подсказки JVM для " + plugin.getName() + " (" + failure.getClass().getName() + ")");
            return new String[]{"list"};
        }
    }

    private record BlockSender(String name) implements org.bukkit.command.BlockCommandSender {
        public String getName() { return name; }
        public void sendMessage(String message) { Host.call(23, message); }
        public boolean isOp() { return false; }
        public boolean hasPermission(String permission) { return Permissions.has(permission, false); }
    }
}
