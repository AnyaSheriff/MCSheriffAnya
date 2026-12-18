package probe;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.command.ConsoleCommandSender;
import org.bukkit.entity.Player;
import org.bukkit.permissions.Permissible;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.java.JavaPlugin;
import org.bukkit.scheduler.BukkitScheduler;
import org.bukkit.scheduler.BukkitTask;

// Долгоживущий список удерживает объекты, созданные обработчиками разных команд.
public final class AccessPlugin extends JavaPlugin {
    private static final class Visit {
        final String label;
        Visit(String label) { this.label = label; }
    }

    private final Map<String, Integer> counts = new HashMap<>();
    private final Set<String> seen = new HashSet<>();
    private final List<Visit> first = new ArrayList<>();

    @Override public void onLoad() {
        getLogger().info("before enable " + isEnabled());
    }

    @Override public void onEnable() {
        PluginDescriptionFile d = getDescription();
        getLogger().info(d.getFullName() + "/" + d.getName() + "/" + d.getVersion() + "/"
                + d.getDescription() + "/" + d.getMain() + "/" + isEnabled());
        getCommand("vis").setExecutor(this);
        getCommand("visits").setExecutor(null);
        BukkitScheduler scheduler = getServer().getScheduler();
        BukkitTask task = scheduler.runTaskLater(this, () -> getLogger().info("CANCEL_FAILED"), 3L);
        int id = task.getTaskId();
        boolean queued = scheduler.isQueued(id);
        scheduler.cancelTask(id);
        getLogger().info("scheduled " + (task.getOwner() == this) + "/" + task.isSync()
                + "/" + queued + "/" + scheduler.isQueued(id));
    }

    @Override public boolean onCommand(CommandSender who, Command cmd, String label, String[] args) {
        // Участник получает разрешение и запрет от одного родителя.
        Permissible subject = who;
        boolean denied = who instanceof Player
                ? ((Player) who).isPermissionSet("PROBE.denied")
                : who instanceof ConsoleCommandSender && ((ConsoleCommandSender) who).isPermissionSet("PROBE.denied");
        if (!denied || subject.hasPermission("probe.denied") || !subject.isPermissionSet("probe.member")
                || !who.isPermissionSet(cmd.getPermission()) || who.isPermissionSet("probe.blocked")
                || who.isPermissionSet("probe.missing")) return false;
        String key = who.getName();
        int n = counts.getOrDefault(key, 0) + 1;
        counts.put(key, n);
        if (seen.add(key)) first.add(new Visit(label));
        who.sendMessage(cmd.getName() + "/" + label + "/" + key + "/" + n
                + "/" + first.get(0).label + "/" + seen.size() + "/" + first.size()
                + "/" + cmd.testPermissionSilent(who) + "/" + who.hasPermission(cmd.getPermission())
                + "/" + who.hasPermission("probe.denied"));
        if (args.length > 0) {
            who.sendMessage(cmd.getDescription() + " " + cmd.getUsage()
                    + " " + Integer.parseInt("ff", 16) + " " + "A🚀B".substring(1, 3));
        }
        return true;
    }

    @Override public void onDisable() {
        getLogger().info("after disable " + isEnabled());
    }
}
