package probe;

import java.io.IOException;
import java.io.UncheckedIOException;
import java.nio.file.Files;
import java.nio.file.StandardOpenOption;

import io.papermc.paper.event.player.AsyncChatEvent;
import io.papermc.paper.event.player.ChatEvent;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import net.kyori.adventure.text.minimessage.MiniMessage;
import net.kyori.adventure.text.serializer.ComponentEncoder;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import org.bukkit.Bukkit;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.event.EventHandler;
import org.bukkit.event.HandlerList;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.player.AsyncPlayerChatEvent;
import org.bukkit.event.player.PlayerChangedWorldEvent;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerQuitEvent;
import org.bukkit.plugin.java.JavaPlugin;
import org.bukkit.scoreboard.Criteria;
import org.bukkit.scoreboard.DisplaySlot;

/** Проверка процесса, загрузчика, жизненного цикла и динамических подписок. */
public final class JvmProbe extends JavaPlugin implements Listener {
    private static int instances;
    private boolean listening;
    private int commands;

    private void note(String what) {
        try {
            Files.writeString(getDataFolder().toPath().resolve("state.txt"),
                    what + " " + ProcessHandle.current().pid() + "\n",
                    StandardOpenOption.CREATE, StandardOpenOption.APPEND);
        } catch (IOException failure) {
            throw new UncheckedIOException(failure);
        }
    }

    @Override public void onLoad() {
        if (isEnabled() || ++instances != 1) throw new IllegalStateException();
        note("load");
    }

    @Override public void onEnable() {
        if (!isEnabled() || getClass().getClassLoader() != Thread.currentThread().getContextClassLoader()) {
            throw new IllegalStateException();
        }
        note("enable");
        if (Files.exists(getDataFolder().toPath().resolve("reject"))) {
            throw new IllegalArgumentException("probe-private-example");
        }
        TextChecks.verify();
        saveDefaultConfig();
        if (!getConfig().contains("greeting", true) || getConfig().contains("nonexistent", false)) {
            throw new IllegalStateException("Неверная проверка YAML");
        }
        // Создаём до регистрации слушателей и до входа первого игрока.
        var board = Bukkit.getScoreboardManager().getMainScoreboard();
        var objective = board.registerNewObjective("JvmBar", Criteria.DUMMY, null);
        objective.displayName(Component.text("JvmHeading"));
        if (!"JvmHeading".equals(objective.getDisplayName()) || objective.getTrackedCriteria() != Criteria.create("dummy")) {
            throw new IllegalStateException("Неверное имя или критерий");
        }
        objective.getScore("JvmLine").setScore(7);
        if (board.getObjective(DisplaySlot.SIDEBAR) != null) throw new IllegalStateException("Слот уже занят");
        objective.setDisplaySlot(DisplaySlot.BELOW_NAME);
        if (board.getObjective(DisplaySlot.BELOW_NAME) != objective) throw new IllegalStateException("Нет цели");
        objective.setDisplaySlot(DisplaySlot.SIDEBAR);
        if (board.getObjective(DisplaySlot.BELOW_NAME) != null || board.getObjective(DisplaySlot.SIDEBAR) != objective) {
            throw new IllegalStateException("Неверное перемещение цели");
        }
        getServer().getScheduler().runTaskLater(this, () -> note("task"), 3);
    }

    @Override public java.util.List<String> onTabComplete(CommandSender sender, Command cmd,
            String label, String[] args) {
        if (args.length == 1 && "fail".equals(args[0])) throw new IllegalStateException("probe-private-example");
        if (!(sender instanceof org.bukkit.entity.Player player) || player.getWorld().getTime() < 0
                || player.getPing() < 0 || player.getDisplayName().isEmpty()) throw new IllegalStateException();
        if (args.length == 1 && "many".equals(args[0])) {
            return java.util.stream.IntStream.range(0, 257).mapToObj(i -> "many" + (100 + i)).toList();
        }
        if (args.length == 1 && "bad".equals(args[0])) {
            return java.util.Arrays.asList(null, "bad\nline", "я".repeat(2050), "bad-good");
        }
        return java.util.List.of("slots" + Bukkit.getMaxPlayers());
    }

    @Override public boolean onCommand(CommandSender sender, Command cmd, String label, String[] args) {
        if (args.length == 1 && args[0].equals("reply")) {
            sender.sendMessage("jvm-reply-one");
            sender.sendMessage(net.kyori.adventure.text.Component.text("jvm-reply-two"));
            return true;
        }
        if (sender instanceof org.bukkit.command.ConsoleCommandSender && args.length == 1) {
            if (args[0].equals("throw")) throw new IllegalArgumentException("probe-private-example");
            if (args[0].equals("timeout")) {
                try {
                    Thread.sleep(12_000);
                } catch (InterruptedException stopped) {
                    note("interrupted");
                    Thread.currentThread().interrupt();
                }
                return true;
            }
        }
        if (args.length == 1 && args[0].equals("toggle")) {
            if (listening) HandlerList.unregisterAll(this);
            else getServer().getPluginManager().registerEvents(this, this);
            listening = !listening;
        }
        sender.sendMessage(getConfig().getString("greeting") + "/" + sender.getName() + "/" + cmd.getName()
                + "/" + label + "/" + (++commands) + "/" + listening);
        return true;
    }

    @EventHandler(priority = EventPriority.LOWEST)
    public void beforeCommand(PlayerCommandPreprocessEvent event) {
        switch (event.getMessage()) {
            case "/jvmp blocked" -> {
                event.setCancelled(true);
                event.getPlayer().sendMessage("jvm-prevented");
            }
            case "/jvmp rewrite" -> event.setMessage("/jvmp renamed");
            case "/jvmp restricted" -> event.setMessage("/jaradmin");
            case "/login", "/Register", "/auth", "/changepassword", "/jvmp bad\ninput" ->
                throw new IllegalStateException("Вызван обработчик недопустимой команды");
            default -> { }
        }
    }

    @EventHandler(priority = EventPriority.HIGHEST, ignoreCancelled = true)
    public void afterCommand(PlayerCommandPreprocessEvent event) {
        if (event.getMessage().equals("/jvmp blocked")) throw new IllegalStateException("Отмена проигнорирована");
        if (event.getMessage().equals("/jvmp renamed")) event.setMessage("/jvmp reply");
    }

    @EventHandler(priority = EventPriority.HIGHEST, ignoreCancelled = true)
    public void recipients(AsyncPlayerChatEvent event) {
        if ("jvm-filter-failure".equals(event.getMessage())) {
            event.getRecipients().clear();
            throw new IllegalStateException("probe-private-example");
        }
        if ("jvm-bukkit".equals(event.getMessage())) {
            event.getRecipients().clear();
            event.getRecipients().add(event.getPlayer());
            event.setMessage("jvm-picked");
        }
    }

    @EventHandler(priority = EventPriority.LOW, ignoreCancelled = true)
    public void prepare(AsyncChatEvent event) {
        if (event.originalMessage().equals(Component.text("jvm-bukkit"))
                && (!event.message().equals(Component.text("jvm-picked"))
                    || !event.viewers().equals(java.util.Set.of(event.getPlayer())))) {
            throw new IllegalStateException("Потерян отбор получателей Bukkit");
        }
        if (!event.isAsynchronous()) throw new IllegalStateException("тип события");
        if (event.originalMessage().equals(Component.text("jvm-open"))) {
            event.message(Component.text("jvm-shared"));
            return;
        }
        if (!event.originalMessage().equals(Component.text("jvm-private"))
                && !event.originalMessage().equals(Component.text("jvm-block"))) return;
        event.message(Component.text("jvm-body", NamedTextColor.GOLD));
        event.renderer((author, display, body, viewer) ->
                Component.text("jvm-formatted-" + author.getName() + "-").append(body));
    }

    @EventHandler(priority = EventPriority.HIGHEST, ignoreCancelled = true)
    public void filter(AsyncChatEvent event) {
        if (event.originalMessage().equals(Component.text("jvm-private"))) {
            event.viewers().removeIf(viewer -> !viewer.equals(event.getPlayer()));
        }
    }

    @EventHandler(priority = EventPriority.HIGH, ignoreCancelled = true)
    public void finish(ChatEvent event) {
        if (event.isAsynchronous()) throw new IllegalStateException("тип события");
        if (event.originalMessage().equals(Component.text("jvm-block"))) {
            event.setCancelled(true);
            event.getPlayer().sendMessage("jvm-rejected");
        }
        if (event.originalMessage().equals(Component.text("jvm-private"))
                && (event.viewers().size() != 1 || !event.viewers().contains(event.getPlayer()))) {
            throw new IllegalStateException("получатели");
        }
    }

    @EventHandler public void join(PlayerJoinEvent event) {
        var player = event.getPlayer();
        player.playerListName(Component.text("Tab-" + player.getName()));
        var header = MiniMessage.miniMessage().deserialize(
                "<shadow:#abcdefFF:0>JvmHeader</shadow><!shadow>Off</shadow><shadow:yellow:0.5>Half</shadow>");
        var plain = PlainTextComponentSerializer.plainText();
        ComponentEncoder<Component, String> encoder = plain;
        var line = new StringBuilder(">");
        plain.serialize(line, header);
        if (!">JvmHeaderOffHalf".contentEquals(line)
                || !"JvmHeaderOffHalf".equals(encoder.serialize(header))
                || !"<red>§a".equals(plain.serialize(plain.deserialize("<red>§a")))) {
            throw new IllegalStateException("Неверное преобразование в простой текст");
        }
        player.sendPlayerListHeaderAndFooter(header, Component.text("JvmFooter"));
        if (!player.playerListName().equals(Component.text("Tab-" + player.getName()))
                || !player.playerListHeader().equals(header)
                || !"JvmFooter".equals(player.getPlayerListFooter())) {
            throw new IllegalStateException("Нет заданного оформления Tab");
        }
        var selected = new AsyncChatEvent(player, Component.text("probe"));
        if (selected.hasCustomDelivery()) throw new IllegalStateException("Исходный чат уже отфильтрован");
        var snapshot = java.util.Set.copyOf(selected.viewers());
        selected.viewers().clear();
        selected.viewers().addAll(snapshot);
        if (!selected.hasCustomDelivery()) throw new IllegalStateException("Потерян явный список получателей");
        note("join-" + player.getName());
    }
    @EventHandler public void world(PlayerChangedWorldEvent event) {
        note("world-" + event.getPlayer().getName() + "-" + event.getFrom().getName()
                + "-" + event.getPlayer().getWorld().getName());
    }
    @EventHandler public void quit(PlayerQuitEvent event) { note("quit-" + event.getPlayer().getName()); }

    @Override public void onDisable() {
        if (isEnabled()) throw new IllegalStateException();
        // Далёкий чанк создаётся только сейчас. Нельзя ждать собственный обработчик populate.
        if (Files.exists(getDataFolder().toPath().resolve("read-on-disable"))) {
            int x = listening ? 1_900_000 : -1_900_000;
            if (Bukkit.getWorld("world").getBlockAt(x, 300, 1_900_000).getType() == null) {
                throw new IllegalStateException("Нет ответа от мира");
            }
            note("disabled-world-read");
        }
        note("disable");
    }
}
