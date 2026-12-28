package diagnostic;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

@Mixin(net.minecraft.server.MinecraftServer.class)
public class TickObserver {
    @Inject(method = "tickServer", at = @At("HEAD"))
    private void before(CallbackInfo ci) { if (Diagnostics.active()) Diagnostics.head(); }

    @Inject(method = "tickServer(Ljava/util/function/BooleanSupplier;)V", at = @At("RETURN"))
    private void after(CallbackInfo ci) { if (Diagnostics.active()) Diagnostics.tail(); }
}
