package probe;

import net.fabricmc.api.*;
import net.fabricmc.loader.api.FabricLoader;
import net.fabricmc.fabric.api.command.v2.CommandRegistrationCallback;
import net.fabricmc.fabric.api.event.lifecycle.v1.ServerLifecycleEvents;
import net.fabricmc.fabric.api.event.player.PlayerBlockBreakEvents;
import net.fabricmc.fabric.api.networking.v1.ServerPlayConnectionEvents;
import com.mojang.brigadier.builder.LiteralArgumentBuilder;
import net.minecraft.commands.CommandSourceStack;
import net.minecraft.network.chat.Component;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

public final class TunnelMod implements ModInitializer, DedicatedServerModInitializer {
    private static final Logger LOG = LoggerFactory.getLogger("tunnels");
    private static int online;
    private static int attempts;
    private static int cancelled;

    @Override public void onInitialize() {
        if (FabricLoader.getInstance().getEnvironmentType() == EnvType.SERVER)
            LOG.info("fabric main");
        ServerLifecycleEvents.SERVER_STARTED.register(server -> LOG.info("fabric started"));
        ServerLifecycleEvents.SERVER_STOPPING.register(server -> LOG.info("fabric stopping " + online));
    }

    @Override public void onInitializeServer() {
        LOG.info("fabric server");
        PlayerBlockBreakEvents.BEFORE.register((world, player, pos, state, entity) -> {
            attempts++;
            LOG.info("fabric before " + pos.getX() + "/" + pos.getY() + "/" + pos.getZ() + "/" + (entity != null));
            return pos.getX() != -2 || pos.getY() != 100 || pos.getZ() != 1;
        });
        PlayerBlockBreakEvents.CANCELED.register((world, player, pos, state, entity) -> {
            cancelled++;
            LOG.info("fabric canceled " + pos.getX() + "/" + pos.getY() + "/" + pos.getZ());
        });
        ServerPlayConnectionEvents.JOIN.register((handler, sender, server) -> {
            online++;
            LOG.info("fabric join " + online);
        });
        ServerPlayConnectionEvents.DISCONNECT.register((handler, server) -> {
            online--;
            LOG.info("fabric quit " + online);
        });
        CommandRegistrationCallback.EVENT.register((dispatcher, registry, environment) ->
            dispatcher.register(LiteralArgumentBuilder.<CommandSourceStack>literal("tunnels")
                .executes(ctx -> {
                    CommandSourceStack source = ctx.getSource();
                    source.sendSystemMessage(Component.literal("tunnels/" + source.getTextName() + "/" + online
                            + " attempts=" + attempts + " cancelled=" + cancelled));
                    return 1;
                })));
    }
}
