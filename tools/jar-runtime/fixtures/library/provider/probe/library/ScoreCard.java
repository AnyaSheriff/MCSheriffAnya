package probe.library;

public final class ScoreCard implements ScoreMarker {
    // Вызов метода при загрузке не даёт компилятору встроить начальное число.
    private static final int SEED = Weight.fold("salt", ScoreMath.seed());
    private final int base;

    public ScoreCard(int base) {
        this.base = base;
    }

    public static int score(String input) {
        return Weight.fold(input, SEED);
    }

    public String render(String input) {
        return input + "-" + Integer.toHexString(Weight.fold(input, base));
    }

    // Только отрицательная проба достигает недоступного вызова.
    public static long unsupportedClock() {
        return System.currentTimeMillis();
    }
}
