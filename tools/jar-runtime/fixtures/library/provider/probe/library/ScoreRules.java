package probe.library;

public final class ScoreRules {
    private static int order;

    public static int mark(int digit) {
        order = order * 10 + digit;
        return digit;
    }

    public static int order() {
        return order;
    }

    public interface Base {
        int FIRST = mark(1);
        int raw();
        default int weight() { return raw() + FIRST; }
        static int evaluate(Base target) { return target.weight(); }
    }

    public interface Left extends Base {
        int SECOND = mark(2);
        @Override default int weight() { return Base.super.weight() + SECOND * 2; }
    }

    public interface Right extends Base {
        int THIRD = mark(3);
        default int extra() { return THIRD; }
    }

    // Снаружи пакета доступен только Visible. Вызывающий код
    // не должен ссылаться на сам Hidden для выбора реализации.
    interface Hidden {
        default int offset() { return 53; }
    }

    public interface Visible extends Hidden {}

    public interface Dormant {
        // У интерфейса нет реализации. Инициализатор не нужен при new Entry().
        long NEVER = System.currentTimeMillis();
        int raw();
    }

    public static final class Entry implements Left, Right, Dormant {
        public static final int FOURTH = mark(4);
        @Override public int raw() { return 7; }
    }

    public static final class FromAncestor implements Right {
        @Override public int raw() { return 3; }
        @Override public int weight() { return Right.super.weight() + 9; }
    }

    public static final class OverrideEntry implements Left, Right {
        @Override public int raw() { return 11; }
        @Override public int weight() { return Left.super.weight() * 2; }
    }
}
