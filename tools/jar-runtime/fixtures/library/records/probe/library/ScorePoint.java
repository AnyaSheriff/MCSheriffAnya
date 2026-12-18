package probe.library;

// Тело канонического конструктора меняет аргументы до записи полей.
// Указанная вручную функция чтения отличается от обычного чтения поля.
public record ScorePoint(String name, long key, int score) implements ScoreMarker {
    private static int total = 10;

    public ScorePoint(String name) {
        this(name, defaultKey(), 6);
    }

    private static long defaultKey() {
        return 4294967299L;
    }

    public ScorePoint {
        name = name == null ? "?" : name + "!";
        score = score < 0 ? 0 : score;
        total++;
    }

    @Override public int score() {
        return score + 1;
    }

    public static int total() {
        return total;
    }

    public record Empty() {}

    public record Pair(int x, int y) {
        public Pair(int x, int y) {
            this.x = x;
            this.y = this.x + y;
        }
        public Pair(int x) { this(x, 7); }
    }
}
