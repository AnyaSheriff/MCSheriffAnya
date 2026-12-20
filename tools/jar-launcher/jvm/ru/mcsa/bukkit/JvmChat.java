package ru.mcsa.bukkit;

import io.papermc.paper.chat.ChatRenderer;
import io.papermc.paper.event.player.AbstractChatEvent;
import io.papermc.paper.event.player.AsyncChatEvent;
import io.papermc.paper.event.player.ChatEvent;
import java.util.Arrays;
import java.util.HashSet;
import java.util.Set;
import java.util.StringJoiner;
import net.kyori.adventure.audience.Audience;
import net.kyori.adventure.text.Component;
import org.bukkit.entity.Player;
import org.bukkit.event.EventPriority;

/** Каждый плагин живёт в своём загрузчике. Через ядро передаём только текст и UUID получателей. */
final class JvmChat {
    // Только текущий владелец оформления может использовать этот объект. Ядро последовательно
    // обрабатывает сообщения и не запрашивает оформление из предыдущего сообщения.
    private static ChatRenderer renderer;

    private JvmChat() {}

    static String[] handle(String[] a) {
        if (a.length != 18) throw new IllegalArgumentException("Неверные поля чата");
        int priority = Integer.parseInt(a[2]);
        if (priority < 0 || priority >= EventPriority.values().length) {
            throw new IllegalArgumentException("Неверный приоритет чата");
        }
        Player author = Host.player(a, 4);
        Component body = a[15].isEmpty() ? Component.text(a[13]) : Text.fromJson(a[15]);
        Component original = Component.text(a[14]);
        AbstractChatEvent event = switch (a[1]) {
            case "async_chat" -> new AsyncChatEvent(author, body, original);
            case "sync_chat", "deliver" -> new ChatEvent(author, body, original);
            default -> throw new IllegalArgumentException("Неизвестный сигнал чата");
        };
        event.setCancelled("1".equals(a[3]));
        if ("1".equals(a[17])) {
            if (renderer == null) throw new IllegalStateException("Нет оформления чата");
            event.renderer(renderer);
        }
        renderer = null;
        restore(event.viewers(), a[16]);
        if ("deliver".equals(a[1])) {
            event.deliver();
            return new String[0];
        }
        RuntimeState.firePriority(event, priority);
        String viewers = selection(event.viewers());
        if (event.hasCustomRenderer()) renderer = event.renderer();
        String plain = ((Text) event.message()).plain();
        String component = event.message().equals(Component.text(plain)) ? "" : Text.json(event.message());
        return new String[]{event.isCancelled() ? "1" : "0", plain, component, viewers, renderer == null ? "0" : "1"};
    }

    static void restore(Set<? extends Audience> viewers, String ids) {
        if ("*".equals(ids)) return;
        Set<String> selected = new HashSet<>(Arrays.asList(ids.split(",")));
        viewers.removeIf(viewer -> !selected.contains(id(viewer)));
    }

    static String selection(Set<? extends Audience> viewers) {
        if (!ChatRecipients.selected(viewers)) return "*";
        StringJoiner joined = new StringJoiner(",");
        for (Audience viewer : viewers) joined.add(id(viewer));
        return joined.toString();
    }

    private static String id(Audience viewer) {
        if (!(viewer instanceof Player player)) {
            throw new IllegalArgumentException("JVM поддерживает в чате только получателей-игроков");
        }
        return player.getUniqueId().toString();
    }
}
