"""Sample post-GC heap and DOM counters through the WebView's private DevTools port.

Only numbers cross this connection, so sampling does not add retained strings to
the page the way returning screen text through Edge WebDriver does.
"""

import http.client
import json


class HeapProbe:
    def __init__(self, port, timeout=60):
        if not isinstance(port, int) or not 0 < port <= 65535:
            raise ValueError("Expected the WebView's DevTools port")
        self.port = port
        self.timeout = timeout

    def _page_socket(self):
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        try:
            conn.request("GET", "/json/list")
            targets = json.loads(conn.getresponse().read())
        finally:
            conn.close()
        for target in targets:
            url = target.get("webSocketDebuggerUrl", "")
            if target.get("type") == "page" and url.startswith(f"ws://127.0.0.1:{self.port}/"):
                return url
        raise RuntimeError("No page target on the WebView's DevTools port")

    def sample(self):
        from websockets.sync.client import connect

        with connect(self._page_socket(), max_size=None, open_timeout=10, close_timeout=5) as socket:
            sequence = 0

            def call(method):
                nonlocal sequence
                sequence += 1
                socket.send(json.dumps({"id": sequence, "method": method, "params": {}}))
                while True:
                    message = json.loads(socket.recv(timeout=self.timeout))
                    if message.get("id") == sequence:
                        if "error" in message:
                            raise RuntimeError(f"{method}: {message['error'].get('message')}")
                        return message.get("result", {})

            # Two collections: the first can leave objects that only become garbage
            # once finalizers and weak callbacks from the first pass have run.
            call("HeapProfiler.collectGarbage")
            call("HeapProfiler.collectGarbage")
            heap = call("Runtime.getHeapUsage")
            dom = call("Memory.getDOMCounters")
        return {"heap_used_bytes": heap.get("usedSize"), "heap_total_bytes": heap.get("totalSize"),
                "dom_documents": dom.get("documents"), "dom_nodes": dom.get("nodes"),
                "dom_listeners": dom.get("jsEventListeners")}
