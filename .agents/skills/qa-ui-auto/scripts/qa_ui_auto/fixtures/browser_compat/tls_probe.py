"""Verify a trusted lab leaf over loopback using the default Windows roots."""
import socket
import ssl
from concurrent.futures import ThreadPoolExecutor

from .package import check


def probe(folder, good, name):
    server = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    server.load_cert_chain(folder / f"cert-{good}.pem", folder / f"key-{good}.pem")
    client = ssl.create_default_context()
    with socket.socket() as listener, ThreadPoolExecutor(1) as pool:
        listener.bind(("127.0.0.1", 0))
        listener.listen(1)
        listener.settimeout(6)

        def serve():
            conn, _ = listener.accept()
            with conn:
                conn.settimeout(6)
                try:
                    with server.wrap_socket(conn, server_side=True) as channel:
                        channel.sendall(b"ok")
                except (ssl.SSLError, ConnectionResetError):
                    if good:
                        raise

        done = pool.submit(serve)
        with socket.create_connection(listener.getsockname(), timeout=6) as sock:
            try:
                with client.wrap_socket(sock, server_hostname=name) as channel:
                    check(good and channel.recv(2) == b"ok", "Unexpected TLS response or hostname acceptance")
            except ssl.SSLCertVerificationError as error:
                if good or error.verify_code != 62:  # X509_V_ERR_HOSTNAME_MISMATCH
                    raise
        done.result(timeout=8)
