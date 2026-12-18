package probe;

import java.util.Objects;
import net.fabricmc.api.DedicatedServerModInitializer;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.ModInitializer;
import net.fabricmc.fabric.api.command.v2.CommandRegistrationCallback;
import net.fabricmc.fabric.api.entity.event.v1.ServerPlayerEvents;
import net.fabricmc.fabric.api.event.lifecycle.v1.ServerLifecycleEvents;
import net.fabricmc.fabric.api.event.lifecycle.v1.ServerTickEvents;
import net.fabricmc.fabric.api.event.player.PlayerBlockBreakEvents;
import net.fabricmc.fabric.api.networking.v1.PacketSender;
import net.fabricmc.fabric.api.networking.v1.ServerPlayConnectionEvents;
import net.fabricmc.loader.api.FabricLoader;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;

// Отдельная метка на каждое событие позволяет заметить пропуски и повторные вызовы.
public final class NamedEvents implements ModInitializer, DedicatedServerModInitializer {
    private static boolean tickStarted;
    private static boolean tickEnded;

    // Проверяем также класс с методом, объявленным по контракту события.
    private static final class Finish implements ServerTickEvents.EndTick {
        @Override public void onEndTick(MinecraftServer server) {
            if (!tickEnded) {
                tickEnded = true;
                System.out.println("named tick end");
            }
        }
    }

    @Override public void onInitialize() {
        FabricLoader loader = FabricLoader.getInstance();
        if (loader.getEnvironmentType() == EnvType.SERVER && !loader.isDevelopmentEnvironment())
            System.out.println("named main");
        ServerLifecycleEvents.SERVER_STARTING.register(server -> System.out.println("named starting"));
        // Обобщённый вызов требует приведения к Event после стирания типа.
        Objects.requireNonNull(ServerLifecycleEvents.SERVER_STARTED).register(server -> {
            Object value = server;
            if ((MinecraftServer) value == server && !(value instanceof EnvType))
                System.out.println("named started");
        });
        ServerLifecycleEvents.SERVER_STOPPING.register(server -> System.out.println("named stopping"));
        ServerLifecycleEvents.SERVER_STOPPED.register(server -> System.out.println("named stopped"));
    }

    @Override public void onInitializeServer() {
        System.out.println("named server");
        CommandRegistrationCallback.EVENT.register((dispatcher, registry, environment) ->
            System.out.println("named commands"));
        ServerTickEvents.START_SERVER_TICK.register(server -> {
            if (!tickStarted) {
                tickStarted = true;
                System.out.println("named tick start");
            }
        });
        ServerTickEvents.END_SERVER_TICK.register(new Finish());
        ServerPlayConnectionEvents.JOIN.register((handler, sender, server) -> {
            Object connection = handler;
            Object packets = sender;
            if ((ServerGamePacketListenerImpl) connection == handler && (PacketSender) packets == sender
                    && !(connection instanceof String))
                System.out.println("named play join");
        });
        ServerPlayConnectionEvents.DISCONNECT.register((handler, server) ->
            System.out.println("named play disconnect"));
        ServerPlayerEvents.JOIN.register(player -> System.out.println("named player join"));
        ServerPlayerEvents.LEAVE.register(player -> System.out.println("named player leave"));
        PlayerBlockBreakEvents.BEFORE.register((world, player, pos, state, entity) -> {
            System.out.println("named before");
            return true;
        });
        PlayerBlockBreakEvents.AFTER.register((world, player, pos, state, entity) ->
            System.out.println("named after"));
        PlayerBlockBreakEvents.CANCELED.register((world, player, pos, state, entity) ->
            System.out.println("named canceled"));
    }
}
