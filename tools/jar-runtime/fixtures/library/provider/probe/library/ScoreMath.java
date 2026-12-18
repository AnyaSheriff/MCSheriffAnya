package probe.library;

// Статический путь не вызывает конструктор или метод экземпляра.
abstract class ScoreMath {
    private static final int SEED = normalize(-17);

    abstract int unused();

    private static int normalize(int value) {
        return value < 0 ? -value : value;
    }

    static int seed() {
        return SEED;
    }
}
