package ru.sheriffanya.mcsa;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.FutureTask;
import java.util.concurrent.TimeUnit;
import org.junit.Test;
import static org.junit.Assert.*;

public final class ServerServiceTest {
    private static final class Child extends Process {
        final CountDownLatch waiting=new CountDownLatch(1),retried=new CountDownLatch(1),exit=new CountDownLatch(1);
        @Override public int waitFor() throws InterruptedException {
            if(waiting.getCount()==0) retried.countDown();
            waiting.countDown();
            exit.await();return 0;
        }
        @Override public int exitValue() {
            if(exit.getCount()!=0) throw new IllegalThreadStateException();
            return 0;
        }
        @Override public void destroy() { throw new AssertionError("Unexpected forced stop"); }
        @Override public OutputStream getOutputStream() { throw new UnsupportedOperationException(); }
        @Override public InputStream getInputStream() { throw new UnsupportedOperationException(); }
        @Override public InputStream getErrorStream() { throw new UnsupportedOperationException(); }
    }

    @Test public void brokenStdinAndInterruptedWaitStillRequireExit() throws Exception {
        Child child=new Child();
        CountDownLatch sent=new CountDownLatch(1);
        FutureTask<Boolean> result=new FutureTask<>(()->{
            ServerService.stopAndWait(child,()->{ sent.countDown();throw new IOException("Closed stdin"); },false);
            return Thread.currentThread().isInterrupted();
        });
        Thread worker=new Thread(result);
        worker.start();
        try {
            assertTrue(child.waiting.await(5,TimeUnit.SECONDS));
            assertEquals(0,sent.getCount());
            worker.interrupt();
            assertTrue(child.retried.await(5,TimeUnit.SECONDS));
            assertFalse(result.isDone());
        } finally { child.exit.countDown(); }
        assertTrue(result.get(5,TimeUnit.SECONDS));
    }

    @Test public void preservesInterruptFromOriginalWait() throws Exception {
        Child child=new Child();child.exit.countDown();
        try {
            ServerService.stopAndWait(child,()->{},true);
            assertTrue(Thread.currentThread().isInterrupted());
        } finally { Thread.interrupted(); }
    }
}
