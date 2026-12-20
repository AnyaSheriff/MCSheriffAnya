package io.papermc.paper.event.player;

import io.papermc.paper.chat.ChatRenderer;
import java.util.ArrayList;
import java.util.Objects;
import java.util.Set;
import net.kyori.adventure.audience.Audience;
import net.kyori.adventure.text.Component;
import org.bukkit.Bukkit;
import org.bukkit.entity.Player;
import org.bukkit.event.Cancellable;
import org.bukkit.event.player.PlayerEvent;
import ru.mcsa.bukkit.ChatRecipients;

// По публичному API https://jd.papermc.io/paper/1.21.11/io/papermc/paper/event/player/AbstractChatEvent.html
public abstract class AbstractChatEvent extends PlayerEvent implements Cancellable {
    private final Component original;
    private final Set<Audience> viewers;
    private Component message;
    private ChatRenderer renderer;
    private boolean cancelled;

    AbstractChatEvent(Player player, boolean async, Component message, Component original) {
        super(player, async);
        this.original = Objects.requireNonNull(original);
        this.message = Objects.requireNonNull(message);
        viewers = new ChatRecipients<>(Bukkit.getOnlinePlayers());
    }

    public final Component originalMessage() { return original; }
    public final Component message() { return message; }
    public final void message(Component value) { message = Objects.requireNonNull(value); }
    public final ChatRenderer renderer() { return renderer == null ? ChatRenderer.defaultRenderer() : renderer; }
    public final void renderer(ChatRenderer value) { renderer = Objects.requireNonNull(value); }
    public final Set<Audience> viewers() { return viewers; }
    public final boolean isCancelled() { return cancelled; }
    public final void setCancelled(boolean value) { cancelled = value; }

    public final boolean hasCustomRenderer() { return renderer != null; }
    public final boolean hasCustomDelivery() {
        return renderer != null || !message.equals(original) || ChatRecipients.selected(viewers);
    }

    public final void deliver() {
        if (cancelled || viewers.isEmpty()) return;
        Component name = getPlayer().displayName();
        ChatRenderer format = renderer();
        for (Audience viewer : new ArrayList<>(viewers)) {
            viewer.sendMessage(format.render(getPlayer(), name, message, viewer));
        }
    }
}
