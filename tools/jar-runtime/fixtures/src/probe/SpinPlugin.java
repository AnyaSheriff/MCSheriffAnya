package probe;
import org.bukkit.command.*;
public final class SpinPlugin extends org.bukkit.plugin.java.JavaPlugin {
    @Override public boolean onCommand(CommandSender s, Command c, String label, String[] args) {
        s.sendMessage("uncommitted spin action");
        while (true) {}
    }
}
