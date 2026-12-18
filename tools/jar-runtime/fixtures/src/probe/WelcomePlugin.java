package probe;

import org.bukkit.command.*;
import org.bukkit.entity.Player;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.event.block.BlockBreakEvent;
import org.bukkit.event.*;
import org.bukkit.event.player.*;
import org.bukkit.plugin.java.JavaPlugin;

public final class WelcomePlugin extends JavaPlugin implements Listener {
    private int joins;
    private int commands;
    private static Node kept;

    static final class Node {
        Node next;
        int number;
        Node(int number) { this.number = number; }
    }

    static Node cycle(int n) {
        Node first = new Node(-1);
        Node last = new Node(n);
        first.next = last;
        last.next = first;
        return first;
    }

    @Override public void onLoad() { getLogger().info("bukkit load"); }
    @Override public void onEnable() {
        getServer().getPluginManager().registerEvents(this, this);
        getCommand("jarhi").setExecutor(this);
        getLogger().info("bukkit enabled");
        getServer().getScheduler().runTaskLater(this, () -> getLogger().info("bukkit delayed " + joins), 3L);
    }
    @Override public void onDisable() { getLogger().info("bukkit disabled " + commands); }

    @EventHandler public void mine(BlockBreakEvent event) {
        Block b = event.getBlock();
        if (b.getType() == Material.GOLD_BLOCK && b.getY() == 100) {
            event.setCancelled(true);
            event.getPlayer().sendMessage("Bukkit отменил добычу " + b.getType().name());
        }
        getLogger().info("bukkit break " + event.getPlayer().getName() + "/" + b.getType().name()
                + "/" + b.getX() + "/" + b.getY() + "/" + b.getZ() + "/" + event.isCancelled());
    }

    @EventHandler public void join(PlayerJoinEvent event) {
        Player player = event.getPlayer();
        joins++;
        player.sendMessage("Добро пожаловать, " + player.getName() + " ✨ " + joins);
    }
    @EventHandler public void quit(PlayerQuitEvent event) {
        getLogger().info("bukkit quit " + event.getPlayer().getName());
    }
    @EventHandler public void chat(AsyncPlayerChatEvent event) {
        if (event.getMessage().equals("hide-me")) event.setCancelled(true);
        if (event.getMessage().startsWith("hi ")) event.setMessage("[JAR] " + event.getMessage());
    }
    @Override public boolean onCommand(CommandSender sender, Command cmd, String label, String[] args) {
        if (cmd.getName().equals("jaradmin")) {
            sender.sendMessage("operator " + sender.getName());
            return true;
        }
        if (args.length == 0) return false;
        if (args[0].equals("many")) {
            String padding = "abcd";
            for (int i = 0; i < 9; i++) padding += padding;
            for (int i = 0; i < 36; i++) sender.sendMessage("part/" + i + "/" + padding + "/end");
            return true;
        }
        if (args[0].equals("gc")) {
            int n = kept == null ? 1 : kept.next.number + 1;
            kept = cycle(n);
            cycle(-2);
            sender.sendMessage("gc/" + kept.next.next.next.number);
            return true;
        }
        if (args[0].equals("rights")) {
            char kind = sender.isOp() ? 'O' : 'P';
            sender.sendMessage(getName() + "/" + kind + "/" + sender.isOp() + "/"
                    + sender.hasPermission("jarwelcome.hi") + "/" + sender.hasPermission("jarwelcome.admin"));
            return true;
        }
        int n = 0;
        for (String value : args) n += value.length();
        commands++;
        String from = sender instanceof Player ? "player" : "console";
        sender.sendMessage(from + "/" + sender.getName() + "/" + label + "/" + args[0]
                + "/" + n + "/" + commands + "/" + joins + " 🚀");
        return true;
    }
}
