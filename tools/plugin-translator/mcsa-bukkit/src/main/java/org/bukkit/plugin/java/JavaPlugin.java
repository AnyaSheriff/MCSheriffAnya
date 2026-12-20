package org.bukkit.plugin.java;
import org.bukkit.*; import org.bukkit.command.*; import org.bukkit.configuration.file.FileConfiguration; import ru.mcsa.bukkit.Host;
public abstract class JavaPlugin implements org.bukkit.plugin.Plugin, TabExecutor {
 private final java.util.Map<String,String> resources=new java.util.LinkedHashMap<>();
 private org.bukkit.plugin.PluginDescriptionFile description;
 public final void embedResource(String path,String text){resources.put(path,text);}
 public final void setDescription(String name, String version, String main){description=new org.bukkit.plugin.PluginDescriptionFile(name,version,main);}
 public final org.bukkit.plugin.PluginDescriptionFile getDescription(){return description;}
 public java.io.File getDataFolder(){return Host.dataFolder();}
 public java.io.InputStream getResource(String path){String value=resources.get(path);return value==null?Host.resource(path):new java.io.ByteArrayInputStream(value.getBytes(java.nio.charset.StandardCharsets.UTF_8));}
 public void saveResource(String path,boolean replace){String value=resources.get(path);if(value==null){Host.saveResource(path,replace);return;}if(replace||!Host.yes(34,path))Host.call(9,path,value);}
 public java.util.logging.Logger getLogger(){return java.util.logging.Logger.getLogger(name);}
 public io.papermc.paper.plugin.configuration.PluginMeta getPluginMeta(){return new io.papermc.paper.plugin.configuration.PluginMeta(){public String getName(){return name;}public String getVersion(){return description.getVersion();}};}
 private FileConfiguration config; private String name="plugin"; private boolean enabled;
 private final java.util.Map<String,PluginCommand> commands=new java.util.LinkedHashMap<>();
 public final void initialize(String n){name=n;enabled=true;}
 public final void mcsaEnabled(boolean value){enabled=value;}
 public final void declareCommand(String n,String description,String usage,int level){Host.call(4,n,description,usage,""+level);PluginCommand c=new PluginCommand(n,this);c.setDescription(description);c.setUsage(usage);commands.put(n,c);}
 public final void declareAlias(String alias,String command,String description,String usage){Host.call(4,alias,description,usage,"0");PluginCommand c=commands.get(command);c.mcsaAlias(alias);commands.put(alias,c);}
 public String getName(){return name;} public final Server getServer(){return Bukkit.getServer();} public final boolean isEnabled(){return enabled;}
 public PluginCommand getCommand(String n){return commands.get(ru.mcsa.bukkit.Permissions.key(n));}
 public FileConfiguration getConfig(){if(config==null)reloadConfig();return config;}
 public void reloadConfig(){config=new FileConfiguration();config.loadFromString(Host.text(8,"config.yml"));}
 public void saveDefaultConfig(){Host.call(26,"config.yml",ru.mcsa.bukkit.RuntimeState.defaultConfig);config=null;} public void saveConfig(){Host.call(9,"config.yml",getConfig().saveToString());}
 public void onLoad(){} public void onEnable(){} public void onDisable(){}
 public boolean onCommand(CommandSender s,Command c,String l,String[] a){return false;}
 public java.util.List<String> onTabComplete(CommandSender s,Command c,String l,String[] a){return null;}
}
