package ru.mcsa.bukkit;

import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeSet;
import org.bukkit.entity.Player;
import org.bukkit.event.Cancellable;
import org.bukkit.event.Event;
import org.bukkit.event.EventHandler;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BlockBreakEvent;
import org.bukkit.event.player.AsyncPlayerChatEvent;
import org.bukkit.event.player.PlayerChangedWorldEvent;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerQuitEvent;

/** Ядро передаёт один приоритет за вызов, чтобы чередовать обработчики разных плагинов. */
final class JvmEvents {
    private static final Map<Class<?>, String> KINDS = Map.of(
            PlayerJoinEvent.class, "join",
            PlayerQuitEvent.class, "quit",
            PlayerChangedWorldEvent.class, "world",
            PlayerCommandPreprocessEvent.class, "pre_command",
            AsyncPlayerChatEvent.class, "chat",
            io.papermc.paper.event.player.AsyncChatEvent.class, "async_chat",
            io.papermc.paper.event.player.ChatEvent.class, "sync_chat",
            BlockBreakEvent.class, "break");

    private record Handler(Method method, Class<?> type, int priority, boolean ignoreCancelled) {}

    // Кэшируем методы, а не экземпляры. Список слушателей для каждого приоритета берёт RuntimeState.
    private static final ClassValue<List<Handler>> HANDLERS = new ClassValue<>() {
        @Override
        protected List<Handler> computeValue(Class<?> type) {
            Set<Method> methods = new LinkedHashSet<>();
            Collections.addAll(methods, type.getMethods());
            Collections.addAll(methods, type.getDeclaredMethods());
            List<Handler> handlers = new ArrayList<>();
            for (Method method : methods) {
                if (method.isSynthetic() || method.isBridge()) continue;
                EventHandler annotation = method.getAnnotation(EventHandler.class);
                if (annotation == null) continue;
                if (method.getParameterCount() != 1
                        || !Event.class.isAssignableFrom(method.getParameterTypes()[0])) {
                    throw new IllegalArgumentException("Для @EventHandler нужен один параметр Event: " + method);
                }
                Class<?> eventType = method.getParameterTypes()[0];
                if (!KINDS.containsKey(eventType)) {
                    throw new UnsupportedOperationException("JVM не поддерживает событие "
                            + eventType.getName() + " в обработчике " + method);
                }
                if (!method.trySetAccessible()) {
                    throw new IllegalStateException("Нет доступа к обработчику " + method);
                }
                handlers.add(new Handler(method, eventType, annotation.priority().ordinal(),
                        annotation.ignoreCancelled()));
            }
            // JVM не гарантирует порядок методов, полученных через отражение.
            handlers.sort(Comparator.comparing(handler -> handler.method().toString()));
            return List.copyOf(handlers);
        }
    };

    private JvmEvents() {}

    static String[] subscriptions() {
        // Доска может быть создана до первого подключения, без обработчика входа.
        Set<String> result = new TreeSet<>();
        result.add("join:" + EventPriority.LOWEST.ordinal());
        result.add("quit:" + EventPriority.LOWEST.ordinal());
        result.add("quit:" + EventPriority.MONITOR.ordinal());
        for (Listener listener : RuntimeState.registeredListeners()) {
            for (Handler handler : HANDLERS.get(listener.getClass())) {
                result.add(KINDS.get(handler.type()) + ":" + handler.priority());
            }
        }
        return result.toArray(String[]::new);
    }

    static void dispatch(Listener listener, Event event, int priority) {
        for (Handler handler : HANDLERS.get(listener.getClass())) {
            if (handler.priority() != priority || !handler.type().isInstance(event)) continue;
            // Предыдущий обработчик того же приоритета мог снять или установить отмену.
            if (handler.ignoreCancelled() && event instanceof Cancellable c && c.isCancelled()) continue;
            try {
                handler.method().invoke(listener, event);
            } catch (IllegalAccessException failure) {
                throw new IllegalStateException("Нет доступа к обработчику " + handler.method(), failure);
            } catch (InvocationTargetException failure) {
                Throwable cause = failure.getCause();
                if (cause instanceof RuntimeException error) throw error;
                if (cause instanceof Error error) throw error;
                throw new IllegalStateException("Ошибка обработчика " + handler.method(), cause);
            }
        }
    }

    static String[] fire(String[] a) {
        if (a.length != 18 || !"event".equals(a[0])) {
            throw new IllegalArgumentException("Неверный запрос события JVM");
        }
        int priority = Integer.parseInt(a[2]);
        if (priority < 0 || priority > EventPriority.MONITOR.ordinal()) {
            throw new IllegalArgumentException("Неизвестный приоритет события JVM: " + a[2]);
        }
        boolean cancelled = switch (a[3]) {
            case "0" -> false;
            case "1" -> true;
            default -> throw new IllegalArgumentException("Неверный признак отмены события JVM");
        };
        // Поля 4..12 образуют снимок игрока. Для блока берём измерение из того же снимка.
        Player player = Host.player(a, 4);
        Event event = switch (a[1]) {
            case "join" -> new PlayerJoinEvent(player, a[13]);
            case "quit" -> new PlayerQuitEvent(player, a[13]);
            case "world" -> new PlayerChangedWorldEvent(player, new RemoteWorld(Integer.parseInt(a[14])));
            case "chat" -> {
                var chat = new AsyncPlayerChatEvent(player, a[13]);
                JvmChat.restore(chat.getRecipients(), a[14]);
                yield chat;
            }
            case "pre_command" -> new PlayerCommandPreprocessEvent(player, a[13]);
            case "break" -> new BlockBreakEvent(new RemoteBlock(new RemoteWorld(Integer.parseInt(a[7])),
                    Integer.parseInt(a[14]), Integer.parseInt(a[15]), Integer.parseInt(a[16]),
                    a[17].isEmpty() ? null : a[17]), player);
            default -> throw new IllegalArgumentException("Неизвестное событие JVM: " + a[1]);
        };
        if (event instanceof Cancellable c) c.setCancelled(cancelled);
        if (priority == EventPriority.LOWEST.ordinal()) {
            if (event instanceof PlayerJoinEvent) MainScoreboard.forPlayer(player.getUniqueId()).sync(player);
            if (event instanceof PlayerQuitEvent) ArmorChanges.leave(player);
        }
        RuntimeState.firePriority(event, priority);
        if (event instanceof PlayerQuitEvent && priority == EventPriority.MONITOR.ordinal()) {
            RemoteBossBar.leave(player);
            MainScoreboard.leave(player.getUniqueId());
        }
        if (event instanceof Cancellable c) cancelled = c.isCancelled();
        String message = event instanceof AsyncPlayerChatEvent chat ? chat.getMessage()
                : event instanceof PlayerCommandPreprocessEvent command ? command.getMessage() : a[13];
        if (message == null || message.indexOf('\0') >= 0) {
            throw new IllegalArgumentException("Недопустимый текст сообщения события JVM");
        }
        if (event instanceof AsyncPlayerChatEvent chat) {
            return new String[]{cancelled ? "1" : "0", message, JvmChat.selection(chat.getRecipients())};
        }
        return new String[]{cancelled ? "1" : "0", message};
    }
}
