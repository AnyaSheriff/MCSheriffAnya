package org.bukkit.command;
public abstract class Command {
 private final String name;
 private final java.util.List<String> aliases=new java.util.ArrayList<>();
 public java.util.List<String> getAliases(){return java.util.Collections.unmodifiableList(aliases);}
 public final void mcsaAlias(String alias){aliases.add(alias);}
 private String description="",usage="";
 protected Command(String name){this.name=name;}
 public String getName(){return name;}
 public String getDescription(){return description;}
 public Command setDescription(String text){description=text;return this;}
 public String getUsage(){return usage;}
 public Command setUsage(String text){usage=text;return this;}
 public abstract String getPermission();
 public abstract void setPermission(String permission);
 public abstract boolean testPermissionSilent(CommandSender sender);
}
