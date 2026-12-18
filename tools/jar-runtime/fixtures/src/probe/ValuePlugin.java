package probe;

import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.plugin.java.JavaPlugin;

public final class ValuePlugin extends JavaPlugin {
    @Override public boolean onCommand(CommandSender sender, Command cmd, String label, String[] args) {
        if (args.length != 1) return false;
        int i = Integer.parseInt(args[0]);
        sender.sendMessage(ValueCases.eval(i));
        return true;
    }
}
