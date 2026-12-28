//! Разрешение только явных сигнатур. Совпадения одного имени метода
//! недостаточно. Перегрузки, которых нет в таблице, отказывают до onLoad.
use crate::class::Member;
use crate::runtime::{Handle, Hook, JAVA_PLUGIN};
use crate::translate::Mode;

const BUKKIT_BREAK: &str = "org/bukkit/event/block/BlockBreakEvent";
const BLOCK: &str = "org/bukkit/block/Block";
const BLOCK_POS: &str = "net/minecraft/core/BlockPos";
const DESCRIPTION: &str = "org/bukkit/plugin/PluginDescriptionFile";
const COMMAND: &str = "org/bukkit/command/Command";
const PLUGIN_COMMAND: &str = "org/bukkit/command/PluginCommand";
const ACCOUNT: &str = "org/bukkit/command/CommandSender";
const CONSOLE: &str = "org/bukkit/command/ConsoleCommandSender";
const BLOCK_SENDER: &str = "org/bukkit/command/BlockCommandSender";
const PLAYER: &str = "org/bukkit/entity/Player";
const FABRIC_EVENT: &str = "Lnet/fabricmc/fabric/api/event/Event;";

pub(crate) fn constant(k: &Member) -> Option<Handle> {
    Some(match (k.owner.as_ref(), k.name.as_ref(), k.desc.as_ref()) {
        ("java/lang/System","out","Ljava/io/PrintStream;") => Handle::Print,
        ("java/lang/System","err","Ljava/io/PrintStream;") => Handle::ErrorPrint,
        (owner, name, FABRIC_EVENT) => Handle::Hook(super::fabric::hook(owner, name)?),
        ("org/bukkit/Material",name,"Lorg/bukkit/Material;") if !name.is_empty()
            && name.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_') =>
                Handle::Material(k.name.clone()),
        ("net/fabricmc/api/EnvType","SERVER","Lnet/fabricmc/api/EnvType;") => Handle::Dedicated,
        ("net/fabricmc/api/EnvType","CLIENT","Lnet/fabricmc/api/EnvType;") => Handle::ClientEnvironment,
        // В пробе 1.21.11 повторное чтение возвращает один объект с представлением "{}".
        ("net/minecraft/class_2583","field_24360","Lnet/minecraft/class_2583;") => Handle::Style(super::style::Style::empty()),
        // enum.name() в отдельной пробе возвращает GRAY, строковое значение — §7.
        ("net/minecraft/class_124","field_1080","Lnet/minecraft/class_124;") => Handle::Gray,
        _ => return None,
    })
}

#[derive(Clone,Copy,Debug)]
pub(crate) enum Builtin {
    Arrays(super::arrays::Method),
    Io(super::io::Method),
    Constructor, Require, Text, StringOp, Boxing, ClassToken, Math, Floating, Collection, Buffer, Print, Logger, Log,
    PluginName, Server, Manager, Scheduler, Events, GetCommand, CommandName,
    Description, DescriptionField, Enabled, CommandField, CommandAllowed, PluginOwner, PlayerServer,
    TaskInfo, TaskQueue, CancelTaskId, CancelTasks, TabCompleter, FabricInfo,
    Executor, CommandAliases, Name, Op, UserId, SendMessage, EventPlayer, Broadcast, Later, CancelTask,
    EventBlock, Coordinate(usize), Material, MaterialName,
    ChatMessage, ChatSet, Cancel, Cancelled, Loader, Environment, Development, GameVersion, EnvValues, EnvValueOf,
    Listen, CommandLiteral, Execute, Dispatch, Source, Player, GameText, ReadGameText, ApplyStyle, StyleColor, StyleItalic, SendText,
    SdkListen(Hook), SdkCommand, SdkEvery, SdkReply, SdkSend, SdkArg, SdkLabel, SdkUuid,
}

pub(crate) fn resolve(key: &Member, subclass: bool, mode: Mode) -> Option<Builtin> {
    use Builtin::*;
    if !subclass && let Some(op) = super::arrays::resolve(key, mode) { return Some(Arrays(op)); }
    if !subclass && let Some(op) = super::io::resolve(key, mode) { return Some(Io(op)); }
    if !subclass && super::strings::resolve(key, mode) { return Some(StringOp); }
    if !subclass && super::boxing::resolve(key, mode) { return Some(Boxing); }
    if !subclass && super::class_token::resolve(key, mode) { return Some(ClassToken); }
    if !subclass && super::math::resolve(key, mode) { return Some(Math); }
    if !subclass && super::floating::resolve(key, mode) { return Some(Floating); }
    if !subclass && super::fabric_metadata::resolve(key, mode) { return Some(FabricInfo); }
    if !subclass && super::collections::resolve(key, mode) { return Some(Collection); }
    let (owner,n,d) = (key.owner.as_ref(),key.name.as_ref(),key.desc.as_ref());
    // Запрос штатного загрузчика и проверка поведения в 1.21.11.
    // Принимаем только проверенную сигнатуру.
    if !subclass && mode == Mode::Static && owner == "net/minecraft/class_2561"
        && n == "method_43470" && d == "(Ljava/lang/String;)Lnet/minecraft/class_5250;" {
        return Some(GameText);
    }
    if !subclass && mode == Mode::Virtual && owner == "com/mojang/brigadier/Message"
        && n == "getString" && d == "()Ljava/lang/String;" {
        return Some(ReadGameText);
    }
    if !subclass && mode == Mode::Virtual && owner == "net/minecraft/class_2583"
        && n == "method_10977" && d == "(Lnet/minecraft/class_124;)Lnet/minecraft/class_2583;" {
        return Some(StyleColor);
    }
    if !subclass && mode == Mode::Virtual && owner == "net/minecraft/class_2583"
        && n == "method_10978" && d == "(Ljava/lang/Boolean;)Lnet/minecraft/class_2583;" {
        return Some(StyleItalic);
    }
    if !subclass && mode == Mode::Virtual && owner == "net/minecraft/class_5250"
        && n == "method_10862" && d == "(Lnet/minecraft/class_2583;)Lnet/minecraft/class_5250;" {
        return Some(ApplyStyle);
    }
    let want_static = matches!(owner, "org/bukkit/Bukkit"|"org/slf4j/LoggerFactory"|"java/util/Objects"|"net/fabricmc/api/EnvType"|
        "net/minecraft/text/Text"|"net/minecraft/network/chat/Component"|
        "net/minecraft/server/command/CommandManager"|"net/minecraft/commands/Commands")
        || matches!((owner,n),("java/lang/String","valueOf")|
            ("java/util/logging/Logger","getLogger")|("net/fabricmc/loader/api/FabricLoader","getInstance")|
            ("com/mojang/brigadier/builder/LiteralArgumentBuilder","literal"));
    if want_static != (mode == Mode::Static) { return None; }
    let class = if subclass { JAVA_PLUGIN } else { owner };
    Some(match (class,n,d) {
        ("java/lang/Object"|JAVA_PLUGIN,"<init>","()V") if mode == Mode::Special => Constructor,
        ("java/util/Objects","requireNonNull","(Ljava/lang/Object;)Ljava/lang/Object;") => Require,
        ("java/lang/String","valueOf","(I)Ljava/lang/String;"|"(J)Ljava/lang/String;"|"(Z)Ljava/lang/String;"|
            "(C)Ljava/lang/String;"|"(Ljava/lang/Object;)Ljava/lang/String;") => Text,
        ("java/lang/StringBuilder","<init>","()V"|"(I)V"|"(Ljava/lang/String;)V"|
            "(Ljava/lang/CharSequence;)V") if mode == Mode::Special => Buffer,
        ("java/lang/StringBuilder","append","(I)Ljava/lang/StringBuilder;"|"(J)Ljava/lang/StringBuilder;"|
            "(Ljava/lang/String;)Ljava/lang/StringBuilder;"|"(Ljava/lang/Object;)Ljava/lang/StringBuilder;"|
            "(Ljava/lang/CharSequence;)Ljava/lang/StringBuilder;"|"(Ljava/lang/CharSequence;II)Ljava/lang/StringBuilder;"|
            "(Z)Ljava/lang/StringBuilder;"|"(C)Ljava/lang/StringBuilder;") |
        ("java/lang/StringBuilder","toString","()Ljava/lang/String;") if mode == Mode::Virtual => Buffer,
        ("java/io/PrintStream","println","(Ljava/lang/String;)V"|"(I)V"|"(Z)V"|"()V"|"(Ljava/lang/Object;)V") => Print,
        ("java/util/logging/Logger","getLogger","(Ljava/lang/String;)Ljava/util/logging/Logger;") |
        ("org/slf4j/LoggerFactory","getLogger","(Ljava/lang/String;)Lorg/slf4j/Logger;") |
        (JAVA_PLUGIN|"org/bukkit/plugin/Plugin"|"org/bukkit/Server"|"org/bukkit/Bukkit","getLogger","()Ljava/util/logging/Logger;") => Logger,
        ("java/util/logging/Logger","info"|"warning"|"severe","(Ljava/lang/String;)V") |
        ("org/slf4j/Logger","info"|"warn"|"error"|"debug","(Ljava/lang/String;)V"|"(Ljava/lang/String;Ljava/lang/Object;)V") |
        ("ru/mcsa/modapi/Context","log","(Ljava/lang/String;)V") => Log,
        (JAVA_PLUGIN|"org/bukkit/plugin/Plugin","getName","()Ljava/lang/String;") => PluginName,
        (JAVA_PLUGIN|"org/bukkit/plugin/Plugin","getDescription","()Lorg/bukkit/plugin/PluginDescriptionFile;") => Description,
        (JAVA_PLUGIN|"org/bukkit/plugin/Plugin","isEnabled","()Z") => Enabled,
        (DESCRIPTION,"getName"|"getFullName"|"getMain"|"getVersion"|"getDescription","()Ljava/lang/String;") => DescriptionField,
        (JAVA_PLUGIN|"org/bukkit/plugin/Plugin"|"org/bukkit/Bukkit","getServer","()Lorg/bukkit/Server;") => Server,
        (ACCOUNT|CONSOLE|BLOCK_SENDER|PLAYER|"org/bukkit/entity/Entity","getServer","()Lorg/bukkit/Server;") => PlayerServer,
        ("org/bukkit/Server"|"org/bukkit/Bukkit","getPluginManager","()Lorg/bukkit/plugin/PluginManager;") => Manager,
        ("org/bukkit/Server"|"org/bukkit/Bukkit","getScheduler","()Lorg/bukkit/scheduler/BukkitScheduler;") => Scheduler,
        ("org/bukkit/plugin/PluginManager","registerEvents","(Lorg/bukkit/event/Listener;Lorg/bukkit/plugin/Plugin;)V") => Events,
        (JAVA_PLUGIN,"getCommand","(Ljava/lang/String;)Lorg/bukkit/command/PluginCommand;") => GetCommand,
        (COMMAND|PLUGIN_COMMAND,"getName"|"getLabel","()Ljava/lang/String;") => CommandName,
        (COMMAND|PLUGIN_COMMAND,"getDescription"|"getUsage"|"getPermission","()Ljava/lang/String;") => CommandField,
        (COMMAND|PLUGIN_COMMAND,"testPermissionSilent","(Lorg/bukkit/command/CommandSender;)Z") => CommandAllowed,
        (PLUGIN_COMMAND,"getPlugin","()Lorg/bukkit/plugin/Plugin;") |
        ("org/bukkit/scheduler/BukkitTask","getOwner","()Lorg/bukkit/plugin/Plugin;") => PluginOwner,
        (COMMAND|PLUGIN_COMMAND,"getAliases","()Ljava/util/List;") if mode == Mode::Virtual => CommandAliases,
        (PLUGIN_COMMAND,"getExecutor","()Lorg/bukkit/command/CommandExecutor;") |
        (PLUGIN_COMMAND,"setExecutor","(Lorg/bukkit/command/CommandExecutor;)V") if mode == Mode::Virtual => Executor,
        (PLUGIN_COMMAND,"setTabCompleter","(Lorg/bukkit/command/TabCompleter;)V") |
        (PLUGIN_COMMAND,"getTabCompleter","()Lorg/bukkit/command/TabCompleter;") => TabCompleter,
        (ACCOUNT|CONSOLE|BLOCK_SENDER|PLAYER|"org/bukkit/OfflinePlayer","getName","()Ljava/lang/String;") |
        ("ru/mcsa/modapi/Player","name","()Ljava/lang/String;") |
        ("ru/mcsa/modapi/ChatEvent","playerName","()Ljava/lang/String;") |
        ("ru/mcsa/modapi/CommandEvent","senderName","()Ljava/lang/String;") |
        ("net/minecraft/server/command/ServerCommandSource","getName","()Ljava/lang/String;") |
        ("net/minecraft/commands/CommandSourceStack","getTextName","()Ljava/lang/String;") => Name,
        (ACCOUNT|CONSOLE|BLOCK_SENDER|PLAYER|"org/bukkit/permissions/ServerOperator","isOp","()Z") |
        (ACCOUNT|CONSOLE|BLOCK_SENDER|PLAYER|"org/bukkit/permissions/Permissible",
            "hasPermission"|"isPermissionSet","(Ljava/lang/String;)Z") if mode == Mode::Virtual => Op,
        (PLAYER|CONSOLE|"org/bukkit/conversations/Conversable","sendRawMessage","(Ljava/lang/String;)V") |
        (PLAYER|ACCOUNT|CONSOLE|BLOCK_SENDER,"sendPlainMessage","(Ljava/lang/String;)V") |
        (ACCOUNT|CONSOLE|BLOCK_SENDER|PLAYER,"sendMessage","(Ljava/lang/String;)V"|"([Ljava/lang/String;)V")
            if mode == Mode::Virtual => SendMessage,
        ("org/bukkit/entity/Player","getUniqueId","()Ljava/util/UUID;") => UserId,
        ("org/bukkit/event/player/PlayerEvent"|"org/bukkit/event/player/PlayerJoinEvent"|
            "org/bukkit/event/player/PlayerQuitEvent"|"org/bukkit/event/player/AsyncPlayerChatEvent"|BUKKIT_BREAK,"getPlayer","()Lorg/bukkit/entity/Player;") => EventPlayer,
        (BUKKIT_BREAK|"org/bukkit/event/block/BlockEvent","getBlock","()Lorg/bukkit/block/Block;") => EventBlock,
        (BLOCK|BLOCK_POS,"getX","()I") => Coordinate(0),
        (BLOCK|BLOCK_POS,"getY","()I") => Coordinate(1),
        (BLOCK|BLOCK_POS,"getZ","()I") => Coordinate(2),
        (BLOCK,"getType","()Lorg/bukkit/Material;") => Material,
        ("org/bukkit/Material","name"|"toString","()Ljava/lang/String;") => MaterialName,
        ("org/bukkit/Server"|"org/bukkit/Bukkit","broadcastMessage","(Ljava/lang/String;)I") |
        ("ru/mcsa/modapi/Context","broadcast","(Ljava/lang/String;)V") => Broadcast,
        ("org/bukkit/scheduler/BukkitScheduler","runTask","(Lorg/bukkit/plugin/Plugin;Ljava/lang/Runnable;)Lorg/bukkit/scheduler/BukkitTask;") |
        ("org/bukkit/scheduler/BukkitScheduler","runTaskLater","(Lorg/bukkit/plugin/Plugin;Ljava/lang/Runnable;J)Lorg/bukkit/scheduler/BukkitTask;") |
        ("org/bukkit/scheduler/BukkitScheduler","runTaskTimer","(Lorg/bukkit/plugin/Plugin;Ljava/lang/Runnable;JJ)Lorg/bukkit/scheduler/BukkitTask;") => Later,
        ("org/bukkit/scheduler/BukkitTask","cancel","()V") => CancelTask,
        ("org/bukkit/scheduler/BukkitTask","getTaskId","()I") |
        ("org/bukkit/scheduler/BukkitTask","isSync"|"isCancelled","()Z") => TaskInfo,
        ("org/bukkit/scheduler/BukkitScheduler","cancelTask","(I)V") => CancelTaskId,
        ("org/bukkit/scheduler/BukkitScheduler","cancelTasks","(Lorg/bukkit/plugin/Plugin;)V") => CancelTasks,
        ("org/bukkit/scheduler/BukkitScheduler","isQueued"|"isCurrentlyRunning","(I)Z") => TaskQueue,
        ("org/bukkit/event/player/AsyncPlayerChatEvent","getMessage","()Ljava/lang/String;") |
        ("ru/mcsa/modapi/ChatEvent","message","()Ljava/lang/String;") => ChatMessage,
        ("org/bukkit/event/player/AsyncPlayerChatEvent","setMessage","(Ljava/lang/String;)V") => ChatSet,
        ("org/bukkit/event/player/AsyncPlayerChatEvent"|"org/bukkit/event/Cancellable"|BUKKIT_BREAK,"setCancelled","(Z)V") |
        ("ru/mcsa/modapi/ChatEvent","cancel","()V") => Cancel,
        ("org/bukkit/event/player/AsyncPlayerChatEvent"|"org/bukkit/event/Cancellable"|BUKKIT_BREAK,"isCancelled","()Z") => Cancelled,
        ("net/fabricmc/loader/api/FabricLoader","getInstance","()Lnet/fabricmc/loader/api/FabricLoader;") => Loader,
        ("net/fabricmc/loader/api/FabricLoader","getEnvironmentType","()Lnet/fabricmc/api/EnvType;") if mode == Mode::Virtual => Environment,
        ("net/fabricmc/loader/api/FabricLoader","getRawGameVersion","()Ljava/lang/String;") if mode == Mode::Virtual => GameVersion,
        ("net/fabricmc/api/EnvType","values","()[Lnet/fabricmc/api/EnvType;") => EnvValues,
        ("net/fabricmc/api/EnvType","valueOf","(Ljava/lang/String;)Lnet/fabricmc/api/EnvType;") => EnvValueOf,
        ("net/fabricmc/loader/api/FabricLoader","isDevelopmentEnvironment","()Z") if mode == Mode::Virtual => Development,
        ("net/fabricmc/fabric/api/event/Event","register","(Ljava/lang/Object;)V") if mode == Mode::Virtual => Listen,
        ("com/mojang/brigadier/builder/LiteralArgumentBuilder"|"net/minecraft/server/command/CommandManager"|
            "net/minecraft/commands/Commands",
            "literal","(Ljava/lang/String;)Lcom/mojang/brigadier/builder/LiteralArgumentBuilder;") => CommandLiteral,
        ("com/mojang/brigadier/builder/LiteralArgumentBuilder"|"com/mojang/brigadier/builder/ArgumentBuilder",
            "executes","(Lcom/mojang/brigadier/Command;)Lcom/mojang/brigadier/builder/ArgumentBuilder;") => Execute,
        ("com/mojang/brigadier/CommandDispatcher","register",
            "(Lcom/mojang/brigadier/builder/LiteralArgumentBuilder;)Lcom/mojang/brigadier/tree/LiteralCommandNode;") => Dispatch,
        ("com/mojang/brigadier/context/CommandContext","getSource","()Ljava/lang/Object;") => Source,
        ("net/minecraft/server/network/ServerPlayNetworkHandler","getPlayer","()Lnet/minecraft/server/network/ServerPlayerEntity;") => Player,
        ("net/minecraft/text/Text","literal","(Ljava/lang/String;)Lnet/minecraft/text/MutableText;") |
        ("net/minecraft/network/chat/Component","literal",
            "(Ljava/lang/String;)Lnet/minecraft/network/chat/MutableComponent;") => GameText,
        ("net/minecraft/commands/CommandSourceStack","sendSystemMessage","(Lnet/minecraft/network/chat/Component;)V") |
        ("net/minecraft/server/command/ServerCommandSource","sendMessage","(Lnet/minecraft/text/Text;)V") |
        ("net/minecraft/server/network/ServerPlayerEntity","sendMessage","(Lnet/minecraft/text/Text;Z)V") => SendText,
        ("ru/mcsa/modapi/Context","onStart","(Ljava/lang/Runnable;)V") => SdkListen(Hook::Start),
        ("ru/mcsa/modapi/Context","onStop","(Ljava/lang/Runnable;)V") => SdkListen(Hook::Stop),
        ("ru/mcsa/modapi/Context","onJoin","(Ljava/util/function/Consumer;)V") => SdkListen(Hook::Join),
        ("ru/mcsa/modapi/Context","onQuit","(Ljava/util/function/Consumer;)V") => SdkListen(Hook::Quit),
        ("ru/mcsa/modapi/Context","onChat","(Ljava/util/function/Consumer;)V") => SdkListen(Hook::Chat),
        ("ru/mcsa/modapi/Context","onCommand","(Ljava/lang/String;ILjava/util/function/Consumer;)V") => SdkCommand,
        ("ru/mcsa/modapi/Context","every","(ILjava/lang/Runnable;)V") => SdkEvery,
        ("ru/mcsa/modapi/Context","reply","(Lru/mcsa/modapi/CommandEvent;Ljava/lang/String;)V") => SdkReply,
        ("ru/mcsa/modapi/Context","message","(Lru/mcsa/modapi/Player;Ljava/lang/String;)V") => SdkSend,
        ("ru/mcsa/modapi/CommandEvent","argument","(I)Ljava/lang/String;") => SdkArg,
        ("ru/mcsa/modapi/CommandEvent","name","()Ljava/lang/String;") => SdkLabel,
        ("ru/mcsa/modapi/ChatEvent","playerUuid","()Ljava/lang/String;") |
        ("ru/mcsa/modapi/Player","uuid","()Ljava/lang/String;") => SdkUuid,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bukkit_sender_overloads_and_command_accessors_require_exact_virtual_calls() {
        for (owner, name, desc) in [
            (ACCOUNT, "sendMessage", "([Ljava/lang/String;)V"),
            (BLOCK_SENDER, "sendMessage", "(Ljava/lang/String;)V"),
            (BLOCK_SENDER, "sendMessage", "([Ljava/lang/String;)V"),
            (CONSOLE, "sendMessage", "(Ljava/lang/String;)V"),
            (CONSOLE, "sendMessage", "([Ljava/lang/String;)V"),
            (PLAYER, "sendMessage", "([Ljava/lang/String;)V"),
            (COMMAND, "getAliases", "()Ljava/util/List;"),
            (PLUGIN_COMMAND, "getAliases", "()Ljava/util/List;"),
            (PLUGIN_COMMAND, "getExecutor", "()Lorg/bukkit/command/CommandExecutor;"),
            (PLUGIN_COMMAND, "setExecutor", "(Lorg/bukkit/command/CommandExecutor;)V"),
        ] {
            let key = Member { owner: owner.into(), name: name.into(), desc: desc.into() };
            assert!(resolve(&key, false, Mode::Virtual).is_some(), "{key}");
            assert!(resolve(&key, false, Mode::Special).is_none(), "{key}");
            assert!(resolve(&key, false, Mode::Static).is_none(), "{key}");
        }
        for (owner, name, desc) in [
            (ACCOUNT, "sendMessage", "([Ljava/lang/Object;)V"),
            (PLAYER, "sendMessage", "(Ljava/lang/String;Ljava/lang/String;)V"),
            (COMMAND, "getAliases", "()[Ljava/lang/String;"),
            (COMMAND, "getExecutor", "()Lorg/bukkit/command/CommandExecutor;"),
            (PLUGIN_COMMAND, "getExecutor", "()Lorg/bukkit/command/TabExecutor;"),
        ] {
            let key = Member { owner: owner.into(), name: name.into(), desc: desc.into() };
            assert!(resolve(&key, false, Mode::Virtual).is_none(), "{key}");
        }
    }

    #[test]
    fn abstract_fabric_calls_require_virtual_dispatch() {
        let loader = "net/fabricmc/loader/api/FabricLoader";
        for (owner, name, desc) in [
            (loader, "getEnvironmentType", "()Lnet/fabricmc/api/EnvType;"),
            (loader, "isDevelopmentEnvironment", "()Z"),
            (loader, "getRawGameVersion", "()Ljava/lang/String;"),
            ("net/fabricmc/fabric/api/event/Event", "register", "(Ljava/lang/Object;)V"),
        ] {
            let key = Member { owner: owner.into(), name: name.into(), desc: desc.into() };
            assert!(resolve(&key, false, Mode::Virtual).is_some(), "{key}");
            assert!(resolve(&key, false, Mode::Special).is_none(), "{key}");
            assert!(resolve(&key, false, Mode::Static).is_none(), "{key}");
        }
    }
}
