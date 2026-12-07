"""Deterministic app-server protocol fixture. No sockets, credentials, or model."""
import json
import os
import sys


def send(**message):
    print(json.dumps(message), flush=True)


def notify(method, **params):
    send(method=method, params=params)


case = sys.argv[1]
signed = case not in ("login", "signed-out")
thread = None
item = turn = None
turns = 0
for raw in sys.stdin:
    req = json.loads(raw)
    method = req.get("method")
    ident = req.get("id")
    params = req.get("params") or {}
    result = {}
    if method == "initialize":
        assert params["capabilities"]["experimentalApi"] is True
        result = {"userAgent": "fixture", "codexHome": os.getcwd()}
    elif method == "initialized":
        continue
    elif method == "account/read":
        assert params["refreshToken"] is False
        result = {"requiresOpenaiAuth": True, "account": {"type": "chatgpt"} if signed else None}
    elif method == "account/login/start":
        assert params == {"type": "chatgptDeviceCode"}
        result = {"type": "chatgptDeviceCode", "loginId": "local-fixture", "userCode": "TEST-ONLY",
                  "verificationUrl": "https://auth.openai.com/codex/device" if case != "login-hostile" else "https://auth.openai.com.evil.example/codex/device"}
        send(id=ident, result=result)
        if case != "login-hostile":
            signed = True
            notify("account/login/completed", loginId="local-fixture", success=True)
        continue
    elif method == "account/logout":
        signed = False
    elif method == "mcpServerStatus/list":
        has_server = case == "unsafe-mcp" and params.get("threadId") is not None
        result = {"data": [{"name": "unexpected"}] if has_server else [], "nextCursor": None}
    elif method == "thread/start":
        assert params["sandbox"] == "read-only" and params["approvalPolicy"] == "never"
        assert params["environments"] == [] and params["runtimeWorkspaceRoots"] == []
        assert params["dynamicTools"] == [] and params["selectedCapabilityRoots"] == []
        assert params["ephemeral"] is True and params["modelProvider"] == "openai"
        thread = f"fixture-thread-{turns + 1}"
        result = {"thread": {"id": thread, "ephemeral": True}, "approvalPolicy": "never",
                  "modelProvider": "openai", "cwd": params["cwd"], "instructionSources": [],
                  "sandbox": {"type": "dangerFullAccess" if case == "unsafe-thread" else "readOnly",
                              "networkAccess": False}}
    elif method == "turn/start":
        assert case not in ("unsafe-thread", "unsafe-mcp", "signed-out")
        assert signed and params["threadId"] == thread
        assert params["sandboxPolicy"] == {"type": "readOnly", "networkAccess": False}
        assert params["environments"] == [] and params["runtimeWorkspaceRoots"] == []
        request = json.loads(params["input"][0]["text"])
        assert request["pinned_context"]["shot"]["id"] == "pinned-shot"
        assert "<<unrelated secret>>" not in str(request)
        turns += 1
        turn = f"fixture-turn-{turns}"
        item = f"fixture-item-{turns}"
        notify("item/agentMessage/delta", threadId=thread, turnId="WRONG", itemId=item, delta="WRONG TURN")
        notify("item/agentMessage/delta", threadId="WRONG", turnId=turn, itemId=item, delta="WRONG THREAD")
        notify("item/agentMessage/delta", threadId=thread, turnId=turn, itemId=item, delta="Pinned ")
        send(id=ident, result={"turn": {"id": turn, "status": "inProgress"}})
        if case == "disconnect":
            sys.exit(0)
        if request["question"] != "hold":
            if case == "unsafe-item":
                notify("item/started", threadId=thread, turnId=turn,
                       item={"id": "tool", "type": "commandExecution"})
            else:
                send(id="tool-request", method="item/commandExecution/requestApproval",
                     params={"threadId": thread, "turnId": turn, "command": "never executed"})
        continue
    elif method is None and ident == "tool-request":
        assert req["error"]["code"] == -32601 and "result" not in req
        notify("item/agentMessage/delta", threadId=thread, turnId=turn, itemId=item, delta="answer")
        notify("item/completed", threadId=thread, turnId=turn,
               item={"id": item, "type": "agentMessage", "text": "Pinned answer."})
        notify("turn/completed", threadId=thread,
               turn={"id": turn, "status": "completed",
                     "items": [{"id": item, "type": "agentMessage", "text": "Pinned answer."}]})
        continue
    elif method == "turn/interrupt":
        assert params == {"threadId": thread, "turnId": turn}
        send(id=ident, result={})
        notify("turn/completed", threadId=thread, turn={"id": turn, "status": "interrupted", "items": []})
        continue
    elif method == "thread/unsubscribe":
        assert params == {"threadId": thread}
    else:
        raise RuntimeError(f"Unexpected fixture RPC: {method}")
    send(id=ident, result=result)
