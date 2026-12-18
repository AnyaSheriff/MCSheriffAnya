package probe;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import org.bukkit.command.BlockCommandSender;
import org.bukkit.conversations.Conversable;
import org.bukkit.command.Command;
import org.bukkit.command.CommandExecutor;
import org.bukkit.command.CommandSender;
import org.bukkit.command.ConsoleCommandSender;
import org.bukkit.command.PluginCommand;
import org.bukkit.command.TabCompleter;
import org.bukkit.command.TabExecutor;
import org.bukkit.entity.Player;
import org.bukkit.plugin.java.JavaPlugin;

// Проверка трёх путей выбора подсказок и различия null и пустого списка.
public final class HintsPlugin extends JavaPlugin {
    private boolean registered;

    static final class Explicit implements TabCompleter {
        final HintsPlugin plugin;
        Explicit(HintsPlugin plugin) { this.plugin = plugin; }

        @Override public List<String> onTabComplete(CommandSender sender, Command cmd, String label, String[] args) {
            String first = args.length == 0 ? "" : args[0];
            if (first.equals("empty")) return Collections.emptyList();
            if (first.equals("fallback") || first.equals("names")) return null;
            if (first.equals("who") && args.length == 2) {
                return Collections.singletonList(sender.getName() + "-" + cmd.getName() + "-" + label
                        + "-" + args.length + "-" + args[1]);
            }
            if (first.equals("emit")) sender.sendMessage("unexpected completion side effect");
            if (first.equals("emit-array")) sender.sendMessage("unexpected completion side effect", "second");
            if (first.equals("task")) {
                plugin.getServer().getScheduler().runTaskLater(plugin, () -> plugin.getLogger().info("unexpected task"), 1L);
            }
            if (first.equals("baditem")) return Collections.singletonList(null);
            if (first.equals("badtext")) return Collections.singletonList("invalid\ncompletion");
            List<String> words = new ArrayList<>();
            if ("amber".startsWith(first)) words.add("amber");
            if ("azure".startsWith(first)) words.add("azure");
            if ("синий".startsWith(first)) words.add("синий");
            return words;
        }
    }

    static final class Executor implements TabExecutor {
        @Override public boolean onCommand(CommandSender sender, Command cmd, String label, String[] args) {
            sender.sendMessage("ran-" + label);
            return true;
        }

        @Override public List<String> onTabComplete(CommandSender sender, Command cmd, String label, String[] args) {
            if (args.length > 0 && args[0].equals("names")) return null;
            return Collections.singletonList("exec-" + label);
        }
    }

    @Override public void onEnable() {
        // Один обработчик у короткого и полного имени. После onEnable только
        // таблица обработчиков удерживает Explicit и захваченную им ссылку.
        PluginCommand alias = getCommand("hx");
        PluginCommand primary = getCommand("hints");
        Executor custom = new Executor();
        registered = alias.getExecutor() == this && alias.getAliases().size() == 1
                && alias.getAliases().get(0).equals("hx") && getCommand("hintreset").getAliases().isEmpty();
        alias.setExecutor(custom);
        registered = registered && primary.getExecutor() == custom;
        primary.setExecutor(null);
        registered = registered && alias.getExecutor() == this;
        alias.setTabCompleter(new Explicit(this));
        PluginCommand reset = getCommand("hintreset");
        reset.setTabCompleter(getCommand("hints").getTabCompleter());
        reset.setTabCompleter(null);
        getCommand("hintlambda").setTabCompleter((sender, cmd, label, args) ->
                Collections.singletonList("lambda-" + label));
        getCommand("hintexec").setExecutor(custom);
        CommandExecutor plain = (sender, cmd, label, args) -> {
            sender.sendMessage("ran-" + label);
            return true;
        };
        getCommand("hintplain").setExecutor(plain);
        registered = registered && getCommand("hintexec").getExecutor() == custom
                && getCommand("hintplain").getExecutor() == plain;
    }

    @Override public List<String> onTabComplete(CommandSender sender, Command cmd, String label, String[] args) {
        if (cmd.getName().equals("hints") && args.length > 0 && args[0].equals("names")) return null;
        return Collections.singletonList("plugin-" + label);
    }

    @Override public boolean onCommand(CommandSender sender, Command cmd, String label, String[] args) {
        Object executor = new Executor();
        Object current = this;
        Object input = args;
        Object caller = sender;
        CharSequence[] sequences = args;
        Object copy = sequences.clone();
        Object name = label;
        Object callback = getCommand("hintlambda").getTabCompleter();
        if (!(executor instanceof TabCompleter) || !(executor instanceof org.bukkit.command.CommandExecutor)
                || !(current instanceof TabExecutor) || !(current instanceof TabCompleter)
                || !(input instanceof Cloneable) || !(input instanceof java.io.Serializable)
                || caller instanceof int[] || caller instanceof String[]
                || copy == input || !(copy instanceof String[])
                || !(name instanceof Comparable) || !(name instanceof java.io.Serializable)
                || !(callback instanceof TabCompleter) || callback instanceof TabExecutor) {
            sender.sendMessage("broken-tab-types");
            return false;
        }
        if (!registered || getCommand("hx").getExecutor() != this || getCommand("hints").getTabCompleter() == null
                || getCommand("hintreset").getTabCompleter() != null) {
            sender.sendMessage("broken-tab-registration");
            return false;
        }
        if (args.length == 1 && args[0].equals("source")) {
            String result = "sender/" + (sender instanceof ConsoleCommandSender) + "/"
                    + (sender instanceof BlockCommandSender) + "/" + (sender instanceof Player) + "/"
                    + (sender instanceof Conversable) + "/" + sender.isOp();
            if (sender instanceof BlockCommandSender) {
                ((BlockCommandSender)sender).sendMessage(result);
            } else {
                sender.sendMessage(result);
            }
            return true;
        }
        if (cmd.getName().equals("hints") && args.length > 0 && args[0].equals("batch")) {
            sender.sendMessage(new String[0]);
            sender.sendMessage(cmd.getName(), cmd.getAliases().get(0), label);
            if (sender instanceof Player) {
                ((Player) sender).sendMessage(args);
            } else if (sender instanceof ConsoleCommandSender) {
                ConsoleCommandSender console = (ConsoleCommandSender) sender;
                console.sendMessage("console");
                console.sendMessage(args);
            }
            return true;
        }
        if (args.length > 0 && args[0].equals("null-item")) sender.sendMessage(new String[]{"first", null});
        if (args.length > 0 && args[0].equals("null-array")) sender.sendMessage((String[]) null);
        sender.sendMessage("ran-" + label);
        return true;
    }
}
