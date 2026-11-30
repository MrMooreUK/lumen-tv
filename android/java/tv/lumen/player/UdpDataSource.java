package tv.lumen.player;

import android.content.Context;
import android.net.Uri;
import android.net.wifi.WifiManager;

import androidx.media3.common.C;
import androidx.media3.datasource.BaseDataSource;
import androidx.media3.datasource.DataSource;
import androidx.media3.datasource.DataSpec;

import java.io.IOException;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.MulticastSocket;
import java.net.NetworkInterface;
import java.net.SocketTimeoutException;
import java.util.Enumeration;

/**
 * MPEG-TS carried as UDP or RTP datagrams (udp:// and rtp:// in a playlist). Packets are gathered
 * on their own thread into a ring, so a brief gap in the network does not stall the decoder, and
 * a burst does not grow into a long delay: once the ring is full the oldest bytes are dropped and
 * playback stays near live.
 */
final class UdpDataSource extends BaseDataSource {

    private static final int RING = 4 * 1024 * 1024;
    private static final int SO_TIMEOUT_MS = 500;
    private static final long READ_TIMEOUT_MS = 8_000;

    private final Context context;
    private final byte[] ring = new byte[RING];
    private final Object lock = new Object();
    private int head, size;
    private volatile boolean closed;
    private boolean opened;
    private boolean rtp;
    private Uri uri;
    private DatagramSocket socket;
    private Thread thread;
    private WifiManager.MulticastLock multicast;

    UdpDataSource(Context context) {
        super(true);
        this.context = context.getApplicationContext();
    }

    @Override
    public long open(DataSpec dataSpec) throws IOException {
        transferInitializing(dataSpec);
        if (dataSpec.position != 0) {
            throw new IOException("udp cannot seek");
        }
        uri = dataSpec.uri;
        String scheme = uri.getScheme() == null ? "" : uri.getScheme();
        rtp = "rtp".equalsIgnoreCase(scheme);
        String host = hostOf(uri);
        int port = uri.getPort();
        if (host == null || port <= 0) {
            throw new IOException("udp address needs a host and port");
        }
        closed = false;
        synchronized (lock) {
            head = 0;
            size = 0;
        }
        try {
            InetAddress addr = InetAddress.getByName(host);
            if (addr.isMulticastAddress()) {
                MulticastSocket ms = new MulticastSocket(null);
                ms.setReuseAddress(true);
                ms.bind(new InetSocketAddress(port));
                ms.setReceiveBufferSize(RING);
                join(ms, addr, port);
                socket = ms;
                holdMulticast();
            } else {
                DatagramSocket ds = new DatagramSocket(null);
                ds.setReuseAddress(true);
                ds.bind(new InetSocketAddress(port));
                ds.setReceiveBufferSize(RING);
                socket = ds;
            }
            socket.setSoTimeout(SO_TIMEOUT_MS);
        } catch (IOException e) {
            quietClose();
            throw e;
        }
        thread = new Thread(new Runnable() {
            @Override
            public void run() {
                receive();
            }
        }, "lumen-udp");
        thread.setDaemon(true);
        thread.start();
        transferStarted(dataSpec);
        opened = true;
        return C.LENGTH_UNSET;
    }

    @Override
    public int read(byte[] buffer, int offset, int length) throws IOException {
        if (length == 0) {
            return 0;
        }
        long deadline = System.currentTimeMillis() + READ_TIMEOUT_MS;
        synchronized (lock) {
            while (size == 0 && !closed) {
                long wait = deadline - System.currentTimeMillis();
                if (wait <= 0) {
                    throw new IOException("udp timed out");
                }
                try {
                    lock.wait(Math.min(wait, 200));
                } catch (InterruptedException e) {
                    Thread.currentThread().interrupt();
                    throw new IOException("udp interrupted");
                }
            }
            if (size == 0) {
                return C.RESULT_END_OF_INPUT;
            }
            int n = Math.min(length, size);
            int tail = (head - size + RING) % RING;
            int first = Math.min(n, RING - tail);
            System.arraycopy(ring, tail, buffer, offset, first);
            if (n > first) {
                System.arraycopy(ring, 0, buffer, offset + first, n - first);
            }
            size -= n;
            bytesTransferred(n);
            return n;
        }
    }

    @Override
    public Uri getUri() {
        return uri;
    }

    @Override
    public void close() {
        if (opened) {
            opened = false;
            transferEnded();
        }
        quietClose();
    }

    private void receive() {
        byte[] pkt = new byte[65536];
        DatagramPacket packet = new DatagramPacket(pkt, pkt.length);
        while (!closed) {
            DatagramSocket s = socket;
            if (s == null) {
                break;
            }
            try {
                s.receive(packet);
            } catch (SocketTimeoutException e) {
                continue;
            } catch (IOException e) {
                break;
            }
            int len = packet.getLength();
            int off = rtp ? rtpPayload(pkt, len) : 0;
            if (off < 0 || off >= len) {
                continue;
            }
            offer(pkt, off, len - off);
        }
    }

    /** Keep the newest bytes. Dropping the oldest holds the stream near live instead of buffering up. */
    private void offer(byte[] src, int offset, int len) {
        if (len <= 0) {
            return;
        }
        if (len > RING) {
            offset += len - RING;
            len = RING;
        }
        synchronized (lock) {
            int overflow = size + len - RING;
            if (overflow > 0) {
                size -= overflow;
            }
            int first = Math.min(len, RING - head);
            System.arraycopy(src, offset, ring, head, first);
            if (len > first) {
                System.arraycopy(src, offset + first, ring, 0, len - first);
            }
            head = (head + len) % RING;
            size += len;
            lock.notifyAll();
        }
    }

    private void quietClose() {
        closed = true;
        DatagramSocket s = socket;
        socket = null;
        if (s != null) {
            s.close();
        }
        Thread t = thread;
        thread = null;
        if (t != null) {
            try {
                t.join(400);
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
            }
        }
        WifiManager.MulticastLock lock = multicast;
        multicast = null;
        if (lock != null && lock.isHeld()) {
            lock.release();
        }
        synchronized (this.lock) {
            this.lock.notifyAll();
        }
    }

    private void holdMulticast() {
        try {
            WifiManager wifi = (WifiManager) context.getSystemService(Context.WIFI_SERVICE);
            if (wifi == null) {
                return;
            }
            WifiManager.MulticastLock lock = wifi.createMulticastLock("lumen-tv");
            lock.setReferenceCounted(false);
            lock.acquire();
            multicast = lock;
        } catch (RuntimeException ignored) {
            // Ethernet sets have no wifi lock to take, and the socket is already joined.
        }
    }

    private static void join(MulticastSocket socket, InetAddress group, int port) throws IOException {
        try {
            socket.joinGroup(group);
            return;
        } catch (IOException first) {
            Enumeration<NetworkInterface> ifs = NetworkInterface.getNetworkInterfaces();
            while (ifs.hasMoreElements()) {
                NetworkInterface ni = ifs.nextElement();
                try {
                    if (!ni.isUp() || ni.isLoopback()) {
                        continue;
                    }
                    socket.joinGroup(new InetSocketAddress(group, port), ni);
                    return;
                } catch (IOException ignored) {
                }
            }
            throw first;
        }
    }

    /** Byte offset of the MPEG-TS payload inside an RTP packet, or 0 when the packet is already TS. */
    static int rtpPayload(byte[] p, int len) {
        if (len >= 188 && p[0] == 0x47) {
            return 0;
        }
        if (len < 12 || (p[0] & 0xC0) != 0x80) {
            return -1;
        }
        int off = 12 + (p[0] & 0x0F) * 4;
        if ((p[0] & 0x10) != 0) {
            if (off + 4 > len) {
                return -1;
            }
            int ext = ((p[off + 2] & 0xFF) << 8 | (p[off + 3] & 0xFF)) * 4;
            off += 4 + ext;
        }
        return off <= len ? off : -1;
    }

    private static String hostOf(Uri uri) {
        String host = uri.getHost();
        if (host == null || host.isEmpty()) {
            String auth = uri.getEncodedAuthority();
            if (auth == null) {
                return null;
            }
            if (auth.startsWith("@")) {
                auth = auth.substring(1);
            }
            int at = auth.lastIndexOf('@');
            if (at >= 0) {
                auth = auth.substring(at + 1);
            }
            int colon = auth.lastIndexOf(':');
            host = colon > 0 ? auth.substring(0, colon) : auth;
        }
        if (host.startsWith("@")) {
            host = host.substring(1);
        }
        return host;
    }
}
