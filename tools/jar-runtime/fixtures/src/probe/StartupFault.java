package probe;

import com.mojang.brigadier.builder.LiteralArgumentBuilder;
import net.fabricmc.api.ModInitializer;
import net.fabricmc.fabric.api.command.v2.CommandRegistrationCallback;
import net.fabricmc.fabric.api.event.lifecycle.v1.ServerLifecycleEvents;
import net.minecraft.commands.CommandSourceStack;
import net.minecraft.network.chat.Component;

public final class StartupFault implements ModInitializer {
    private static int zero;

    @Override public void onInitialize() {
        CommandRegistrationCallback.EVENT.register((dispatcher, registry, environment) -> {
            dispatcher.register(LiteralArgumentBuilder.<CommandSourceStack>literal("startupcheck")
                .executes(ctx -> {
                    ctx.getSource().sendSystemMessage(Component.literal("startupcheck/alpha_fault"));
                    return 1;
                }));
            System.out.println("startup alpha commands");
        });
        // Ошибка нужна после успешной регистрации и открытия мира.
        ServerLifecycleEvents.SERVER_STARTED.register(server -> System.out.println(1 / zero));
    }
}
