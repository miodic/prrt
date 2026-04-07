import threading
import time
import sys
from prrt_py import Sock

SENDER_PORT = 4820
RECEIVER_PORT = 4821

def receiver_worker(barrier, stop_signal):
    receiver = Sock.new_receiver(f"127.0.0.1:{RECEIVER_PORT}", f"127.0.0.1:{SENDER_PORT}")
    barrier.wait()

    received = 0
    total_latency_ns = 0
    min_latency_ns = float('inf')
    max_latency_ns = 0

    while not stop_signal[0]:
        try:
            buf = receiver.receive_with_timeout(2000)
        except TimeoutError:
            print("PRRT socket has no more data, shutting down.")
            break
        except RuntimeError as e:
            if "Terminated" in str(e):
                print("PRRT socket terminated, shutting down.")
            break

        msg = buf.decode('utf-8', errors='ignore')
        parts = msg.split('|')
        
        if len(parts) >= 3:
            index = int(parts[1])
            sent_timestamp_ns = int(parts[2])
            
            current_timestamp_ns = time.time_ns()
            elapsed_ns = max(0, current_timestamp_ns - sent_timestamp_ns)
            elapsed_ms = elapsed_ns / 1_000_000.0

            total_latency_ns += elapsed_ns
            min_latency_ns = min(min_latency_ns, elapsed_ns)
            max_latency_ns = max(max_latency_ns, elapsed_ns)
            received += 1

            avg_latency_ms = (total_latency_ns / received) / 1_000_000.0
            min_ms = min_latency_ns / 1_000_000.0
            max_ms = max_latency_ns / 1_000_000.0

            print(f"APP Received {index:06d} {received}th delay={elapsed_ms:.4f}, avg={avg_latency_ms:.4f}, min={min_ms:.4f}, max={max_ms:.4f}")
        else:
            print(f"WARN: APP Received malformed message: {msg}", file=sys.stderr)

    receiver.close()

def main():
    sender_addr = f"127.0.0.1:{SENDER_PORT}"
    receiver_addr = f"127.0.0.1:{RECEIVER_PORT}"
    target_delay = 100 # ms
    target_plr = 1e-5
    base_message = "Hello PRRT!"
    messages = 1000
    inter_packet_delay = 0.01 # s (0.01s=10ms)
    
    barrier = threading.Barrier(2)
    stop_signal = [False]

    receiver_thread = threading.Thread(target=receiver_worker, args=(barrier, stop_signal))
    receiver_thread.start()

    sender = Sock.new_sender(sender_addr, receiver_addr, target_plr, target_delay)
    barrier.wait()

    
    message_start_instant = time.perf_counter()
    for i in range(messages):
        send_timestamp_ns = time.time_ns()
        message_content = f"{base_message}|{i:06d}|{send_timestamp_ns}"
        bytes_to_send = message_content.encode('utf-8')

        sender.send(bytes_to_send)

        print(f"APP Send     {i+1}: Index {i:06d}, Timestamp: {send_timestamp_ns} ns, Size: {len(bytes_to_send)} bytes")

        target_time = message_start_instant + (inter_packet_delay * (i + 1))
        # spin loop for accuracy.
        while time.perf_counter() < target_time:
            pass

    time.sleep((target_delay * 2) / 1000.0)
    stop_signal[0] = True
    
    sender.close()
    receiver_thread.join()

if __name__ == '__main__':
    main()