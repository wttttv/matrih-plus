package local.matrih.plus;

/** Instrumentation runs inside the target application process. */
public final class PhoneAgent {
    private PhoneAgent() {}
    public static volatile boolean online;
}
