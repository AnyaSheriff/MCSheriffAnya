package probe.consumer;

import net.fabricmc.api.DedicatedServerModInitializer;

// Тот же класс даёт эталон на Java и выполняется в ядре без Java.
// Сравниваем биты, а не округлённый текст и не внутренний формат NaN.
public final class NumberConsumer implements DedicatedServerModInitializer {
    private static final float BIAS = 1.25f;
    private static final double SCALE = -2.75;
    private static float sum;
    private double total;

    @Override public void onInitializeServer() {
        main(new String[0]);
    }

    private static int bits(float value) {
        return Float.floatToIntBits(value);
    }

    private static long bits(double value) {
        return Double.doubleToLongBits(value);
    }

    private static void singles(float a, float b) {
        float diff = a - b;
        float product = a * b;
        float quotient = a / b;
        float remainder = a % b;
        int order = a < b ? -1 : a > b ? 1 : a == b ? 0 : 9;
        System.out.println("f/" + bits(a+b) + "/" + bits(diff) + "/" + bits(product)
            + "/" + bits(quotient) + "/" + bits(remainder) + "/" + bits(-a)
            + "/" + order + "/" + (int) a + "/" + (long) b + "/" + bits((double) a)
            + "/" + Float.isNaN(a) + "/" + Float.isInfinite(b) + "/" + Float.isFinite(quotient));
    }

    private static void doubles(double a, double b) {
        double diff = a - b;
        double product = a * b;
        double quotient = a / b;
        double remainder = a % b;
        int order = a < b ? -1 : a > b ? 1 : a == b ? 0 : 9;
        System.out.println("d/" + bits(a+b) + "/" + bits(diff) + "/" + bits(product)
            + "/" + bits(quotient) + "/" + bits(remainder) + "/" + bits(-a)
            + "/" + order + "/" + (int) a + "/" + (long) b + "/" + bits((float) b)
            + "/" + Double.isNaN(a) + "/" + Double.isInfinite(b) + "/" + Double.isFinite(quotient));
    }

    private static void conversions(int i, long j) {
        NumberConsumer owner = new NumberConsumer();
        double old = owner.total++;
        double updated = owner.total += SCALE;
        float previous = sum++;
        sum += BIAS;
        System.out.println("c/" + bits((float) i) + "/" + bits((double) i)
            + "/" + bits((float) j) + "/" + bits((double) j) + "/" + bits(old)
            + "/" + bits(updated) + "/" + bits(previous) + "/" + bits(sum));
    }

    public static void main(String[] args) {
        singles(1.0f, 0.0f);
        singles(-0.0f, 0.0f);
        singles(-7.875f, 2.0f);
        singles(16777216.0f, 1.0f);
        singles(Float.MAX_VALUE, -Float.MAX_VALUE);
        singles(Float.MIN_NORMAL, Float.MIN_VALUE);
        singles(Float.intBitsToFloat(0x7fc01234), Float.NEGATIVE_INFINITY);
        singles(Float.POSITIVE_INFINITY, Float.NaN);
        doubles(1.0, -0.0);
        doubles(-0.0, 0.0);
        doubles(42.125, -7.125);
        doubles(9007199254740992.0, 1.0);
        doubles(-Double.MAX_VALUE, Double.MAX_VALUE);
        doubles(Double.MIN_NORMAL, Double.MIN_VALUE);
        doubles(Double.longBitsToDouble(0x7ff8000000000034L), Double.POSITIVE_INFINITY);
        doubles(Double.NEGATIVE_INFINITY, Double.NaN);
        conversions(16777217, 9007199254740993L);
        conversions(Integer.MIN_VALUE, Long.MIN_VALUE);
        conversions(Integer.MAX_VALUE, Long.MAX_VALUE);
    }
}
