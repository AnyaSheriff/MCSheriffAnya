package org.bukkit.command;
public final class PluginCommand extends Command {
 private final CommandExecutor owner;
 private TabCompleter completer;
 private String permission="",permissionMessage="У вас нет прав на эту команду.";
 public Command setPermissionMessage(String message){permissionMessage=message==null?"У вас нет прав на эту команду.":message;return this;}
 @Override public String getPermission(){return permission.isEmpty()?null:permission;}
 @Override public void setPermission(String value){permission=value==null?"":value;}
 public boolean testPermissionSilent(CommandSender sender){if(permission.isEmpty())return true;for(String part:permission.split(";"))if(sender.hasPermission(part))return true;return false;}
 public void setTabCompleter(TabCompleter value){completer=value;}
 public TabCompleter getTabCompleter(){return completer;}
 public java.util.List<String> tabComplete(CommandSender sender,String label,String[] args){
  if(!testPermissionSilent(sender))return java.util.Collections.emptyList();
  java.util.List<String> result=completer==null?null:completer.onTabComplete(sender,this,label,args);
  if(result==null&&executor instanceof TabCompleter&&executor!=completer)
   result=((TabCompleter)executor).onTabComplete(sender,this,label,args);
  if(result!=null)return result;
  java.util.List<String> names=new java.util.ArrayList<>();
  String prefix=args.length==0?"":args[args.length-1];
  for(org.bukkit.entity.Player p:org.bukkit.Bukkit.getOnlinePlayers())
   if(p.getName().regionMatches(true,0,prefix,0,prefix.length()))names.add(p.getName());
  return names;
 }
 private CommandExecutor executor; public PluginCommand(String n,CommandExecutor e){super(n);owner=e;executor=e;}
 public void setExecutor(CommandExecutor e){executor=e==null?owner:e;} public CommandExecutor getExecutor(){return executor;}
 public boolean execute(CommandSender s,String l,String[] a){if(!testPermissionSilent(s)){if(!permissionMessage.isEmpty())s.sendMessage(permissionMessage.replace("<permission>",permission));return true;}return executor.onCommand(s,this,l,a);}
}
