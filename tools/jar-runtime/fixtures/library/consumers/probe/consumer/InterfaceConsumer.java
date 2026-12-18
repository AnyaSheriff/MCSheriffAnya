package probe.consumer;

import net.fabricmc.api.DedicatedServerModInitializer;
import probe.library.ScoreRules;
import probe.library.ScoreRules.Base;
import probe.library.ScoreRules.Entry;
import probe.library.ScoreRules.OverrideEntry;
import probe.library.ScoreRules.Right;
import probe.library.ScoreRules.Visible;

public final class InterfaceConsumer implements DedicatedServerModInitializer, Base, Visible {
    @Override public void onInitializeServer() {
        main(new String[0]);
    }

    @Override public int raw() { return 31; }
    @Override public int offset() { return Visible.super.offset() + 1; }

    private static int viaBase(Base receiver) {
        return receiver.weight();
    }

    public static void main(String[] args) {
        int before = ScoreRules.order();
        Entry first = new Entry();
        Right right = first;
        Base second = new OverrideEntry();
        InterfaceConsumer own = new InterfaceConsumer();
        ScoreRules.FromAncestor indirect = new ScoreRules.FromAncestor();
        Base[] view = new Entry[] {first};
        if (!(view instanceof Right[]) || !Base.class.isInstance(first)) return;
        System.out.println("interfaces/" + before + "/" + ScoreRules.order() + "/" + first.weight()
            + "/" + first.extra() + "/" + right.weight() + "/" + viaBase(first)
            + "/" + viaBase(second) + "/" + Base.evaluate(second) + "/" + Base.evaluate(own)
            + "/" + right.raw() + "/" + view[0].raw() + "/" + own.weight()
            + "/" + indirect.weight() + "/" + viaBase(indirect) + "/" + own.offset());
    }
}
