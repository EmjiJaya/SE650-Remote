"""Flask Web Remote for Datavideo SE-650."""

import argparse
import io
import json
from flask import Flask, Response, jsonify, render_template, request
from PIL import Image
from dvip_client import SE650Client
from dvip_cmd import SE650CommandClient, discover_switchers, parse_user_mem
from pic_codec import (
    analyze_pic_10bit,
    decode_mini_to_png,
    decode_pic_to_image,
    encode_image_to_mini,
    encode_image_to_pic,
    unpack_pic_ycbcr,
)

app = Flask(__name__)
app.config["TEMPLATES_AUTO_RELOAD"] = True
client: SE650Client | None = None
cmd_client: SE650CommandClient | None = None


def _get_client() -> SE650Client:
    if client is None:
        raise RuntimeError("DVIP client not initialized")
    return client


def _get_cmd_client() -> SE650CommandClient:
    if cmd_client is None:
        raise RuntimeError("DVIP Command client not initialized")
    return cmd_client


@app.get("/")
def index() -> str:
    return render_template("index.html")


@app.get("/about")
def about_page() -> str:
    return render_template("index.html")


@app.get("/api/state")
def api_state() -> Response:
    return jsonify(_get_client().get_snapshot())


@app.get("/api/controls")
def api_controls() -> Response:
    return jsonify({"controls": _get_client().get_all_controls()})


@app.get("/api/events")
def api_events() -> Response:
    def stream():
        c = _get_client()
        snap = c.get_snapshot()
        last_ver = snap["version"]
        yield f"data: {json.dumps(snap)}\n\n"
        while True:
            upd = c.wait_for_update(last_ver, timeout=15.0)
            if upd is None:
                yield ": ping\n\n"
            else:
                last_ver = upd["version"]
                yield f"data: {json.dumps(upd)}\n\n"

    return Response(stream(), mimetype="text/event-stream")


@app.post("/api/pgm")
def api_pgm() -> tuple[Response, int] | Response:
    data = request.get_json(force=True)
    inp = int(data["input"])
    if not 0 <= inp <= 5:
        return jsonify({"error": "input must be 0..5"}), 400
    _get_client().set_pgm(inp)
    return jsonify({"ok": True})


@app.post("/api/pvw")
def api_pvw() -> tuple[Response, int] | Response:
    data = request.get_json(force=True)
    inp = int(data["input"])
    if not 0 <= inp <= 5:
        return jsonify({"error": "input must be 0..5"}), 400
    _get_client().set_pvw(inp)
    return jsonify({"ok": True})


@app.post("/api/mix-auto")
def api_mix_auto() -> tuple[Response, int] | Response:
    data = request.get_json(force=True)
    inp = int(data["input"])
    if not 0 <= inp <= 5:
        return jsonify({"error": "input must be 0..5"}), 400
    res = _get_client().auto_mix_to(inp)
    return jsonify(res)


@app.post("/api/trans-type")
def api_trans_type() -> tuple[Response, int] | Response:
    data = request.get_json(force=True)
    mode = int(data["mode"])
    if mode not in (0, 1, 2):
        return jsonify({"error": "mode must be 0, 1, or 2"}), 400
    _get_client().set_trans_type(mode)
    return jsonify({"ok": True})


@app.post("/api/wipe-pattern")
def api_wipe_pattern() -> tuple[Response, int] | Response:
    data = request.get_json(force=True)
    pat = int(data["pattern"])
    if not 1 <= pat <= 32:
        return jsonify({"error": "pattern must be 1..32"}), 400
    _get_client().set_wipe_pattern(pat)
    return jsonify({"ok": True})


@app.post("/api/user-mem")
def api_user_mem() -> tuple[Response, int] | Response:
    data = request.get_json(force=True)
    slot = int(data["slot"])
    if not 1 <= slot <= 99:
        return jsonify({"error": "slot must be 1..99"}), 400
    _get_client().recall_user_mem(slot)
    return jsonify({"ok": True})


@app.post("/api/tbar")
def api_tbar() -> Response:
    data = request.get_json(force=True)
    _get_client().set_tbar(float(data["value"]))
    return jsonify({"ok": True})


@app.post("/api/action")
def api_action() -> tuple[Response, int] | Response:
    data = request.get_json(force=True)
    act = data.get("action")
    c = _get_client()
    if act == "auto":
        c.trigger_auto()
    elif act == "cut":
        c.trigger_cut()
    elif act == "dsk_auto":
        c.trigger_dsk_auto()
    elif act == "dsk_cut":
        c.trigger_dsk_cut()
    elif act == "ftb":
        c.trigger_ftb()
    elif act == "ftb_toggle_enable":
        cur = c.get_snapshot()["system"].get("ftb_enable", 0)
        c.set_raw(0x0002008C, 0 if cur else 1, is_float=False)
    else:
        return jsonify({"error": f"unknown action: {act}"}), 400
    return jsonify({"ok": True})


@app.post("/api/toggle")
def api_toggle() -> Response:
    data = request.get_json(force=True)
    cid = int(str(data["cid"]), 0)
    val = int(data["value"])
    _get_client().set_raw(cid, val, is_float=False)
    return jsonify({"ok": True})


@app.post("/api/procamp")
def api_procamp() -> tuple[Response, int] | Response:
    data = request.get_json(force=True)
    inp = int(data["input"])
    if not 1 <= inp <= 4:
        return jsonify({"error": "input must be 1..4"}), 400
    _get_client().set_procamp(
        inp,
        black=data.get("black"),
        chroma=data.get("chroma"),
        white=data.get("white"),
        freeze=data.get("freeze"),
        frame_mode=data.get("frame_mode"),
        remap=data.get("remap"),
    )
    return jsonify({"ok": True})


@app.post("/api/set")
def api_set() -> Response:
    data = request.get_json(force=True)
    _get_client().set_batch(data.get("items", []))
    return jsonify({"ok": True})


@app.post("/api/raw")
def api_raw() -> Response:
    data = request.get_json(force=True)
    cid = int(str(data["cid"]), 0)
    is_float = bool(data.get("is_float", False))
    val = float(data["value"]) if is_float else int(str(data["value"]), 0)
    _get_client().set_raw(cid, val, is_float=is_float)
    return jsonify({"ok": True})


@app.get("/api/stills")
def api_stills_list() -> Response:
    snap = _get_client().get_snapshot()
    return jsonify({
        "slots": snap["stills_present"],
        "current_slot": snap["still_ctrl"]["slot"],
        "buf_src": snap["still_ctrl"]["buf_src"],
        "clips": snap["clips_present"],
    })


@app.get("/api/stills/<int:slot>/name")
def api_still_get_name(slot: int) -> tuple[Response, int] | Response:
    if not 1 <= slot <= 999:
        return jsonify({"error": "slot must be 1..999"}), 400
    try:
        name = _get_cmd_client().get_name(1, slot)
        return jsonify({"slot": slot, "name": name})
    except Exception as exc:
        return jsonify({"error": str(exc)}), 502


@app.post("/api/stills/<int:slot>/name")
def api_still_set_name(slot: int) -> tuple[Response, int] | Response:
    if not 1 <= slot <= 999:
        return jsonify({"error": "slot must be 1..999"}), 400
    data = request.get_json(force=True)
    name = str(data.get("name", ""))[:12]
    try:
        _get_cmd_client().set_name(1, slot, name)
        return jsonify({"ok": True, "slot": slot, "name": name})
    except Exception as exc:
        return jsonify({"error": str(exc)}), 502


@app.get("/api/stills/<int:slot>/thumb.png")
def api_still_thumb(slot: int) -> tuple[Response, int] | Response:
    if not 1 <= slot <= 999:
        return jsonify({"error": "slot must be 1..999"}), 400
    try:
        mini = _get_cmd_client().get_mini_pic(1, slot)
        png = decode_mini_to_png(mini)
        return Response(
            png,
            mimetype="image/png",
            headers={"Cache-Control": "no-store"},
        )
    except Exception as exc:
        return jsonify({"error": str(exc)}), 502


@app.get("/api/stills/<int:slot>/export.png")
def api_still_export_png(slot: int) -> tuple[Response, int] | Response:
    if not 1 <= slot <= 999:
        return jsonify({"error": "slot must be 1..999"}), 400
    try:
        raw = _get_cmd_client().get_still_pic(slot)
        img = decode_pic_to_image(raw)
        buf = io.BytesIO()
        img.save(buf, format="PNG")
        return Response(
            buf.getvalue(),
            mimetype="image/png",
            headers={"Content-Disposition": f'attachment; filename="still{slot:03d}.png"'},
        )
    except Exception as exc:
        return jsonify({"error": str(exc)}), 502


@app.get("/api/stills/<int:slot>/export.pic")
def api_still_export_pic(slot: int) -> tuple[Response, int] | Response:
    if not 1 <= slot <= 999:
        return jsonify({"error": "slot must be 1..999"}), 400
    try:
        raw = _get_cmd_client().get_still_pic(slot)
        return Response(
            raw,
            mimetype="application/octet-stream",
            headers={"Content-Disposition": f'attachment; filename="still{slot:03d}.pic"'},
        )
    except Exception as exc:
        return jsonify({"error": str(exc)}), 502


@app.get("/api/stills/<int:slot>/analyze")
def api_still_analyze(slot: int) -> tuple[Response, int] | Response:
    if not 1 <= slot <= 999:
        return jsonify({"error": "slot must be 1..999"}), 400
    try:
        raw = _get_cmd_client().get_still_pic(slot)
        stats = analyze_pic_10bit(raw)
        stats["slot"] = slot
        return jsonify(stats)
    except Exception as exc:
        return jsonify({"error": str(exc)}), 502


@app.post("/api/stills/<int:slot>/import")
def api_still_import(slot: int) -> tuple[Response, int] | Response:
    if not 1 <= slot <= 999:
        return jsonify({"error": "slot must be 1..999"}), 400
    file = request.files.get("file")
    if file is None or not file.filename:
        return jsonify({"error": "file is required"}), 400
    raw_upload = file.read()
    if not raw_upload:
        return jsonify({"error": "uploaded file is empty"}), 400

    resize_mode = request.form.get("resize_mode", "fit")
    if resize_mode not in ("fit", "cover", "stretch"):
        resize_mode = "fit"
    standard = int(request.form.get("standard", "0"))
    name = (request.form.get("name") or "").strip()[:12]

    try:
        if file.filename.lower().endswith(".pic"):
            unpack_pic_ycbcr(raw_upload)
            pic_bytes = raw_upload
            img = decode_pic_to_image(pic_bytes)
            mini_bytes = encode_image_to_mini(img)
        else:
            img = Image.open(io.BytesIO(raw_upload))
            img.load()
            pic_bytes = encode_image_to_pic(img, standard=standard, resize_mode=resize_mode)
            mini_bytes = encode_image_to_mini(img)

        c = _get_cmd_client()
        c.store_still_pic(slot, pic_bytes)
        c.store_mini_pic(1, slot, mini_bytes)
        if name:
            c.set_name(1, slot, name)
        return jsonify({
            "ok": True,
            "slot": slot,
            "pic_bytes": len(pic_bytes),
            "mini_bytes": len(mini_bytes),
            "name": name,
        })
    except ValueError as exc:
        return jsonify({"error": str(exc)}), 400
    except Exception as exc:
        return jsonify({"error": str(exc)}), 502


@app.post("/api/stills/action")
def api_still_action() -> tuple[Response, int] | Response:
    data = request.get_json(force=True)
    slot = int(data["slot"])
    if not 1 <= slot <= 999:
        return jsonify({"error": "slot must be 1..999"}), 400
    act_map = {"load": 1, "save": 2, "grab": 3, "delete": 4}
    act = str(data.get("action", "")).lower()
    if act not in act_map:
        return jsonify({"error": f"unknown still action: {act}"}), 400
    buf_src = int(data["buf_src"]) if data.get("buf_src") is not None else None
    _get_client().still_action(slot, act_map[act], buf_src=buf_src)
    return jsonify({"ok": True, "slot": slot, "action": act})


@app.get("/api/usermems/<int:slot>/export")
def api_usermem_export(slot: int) -> tuple[Response, int] | Response:
    if not 1 <= slot <= 999:
        return jsonify({"error": "slot must be 1..999"}), 400
    try:
        raw = _get_cmd_client().get_user_mem(slot)
        return Response(
            raw,
            mimetype="application/octet-stream",
            headers={"Content-Disposition": f'attachment; filename="dv{slot:03d}.mem"'},
        )
    except Exception as exc:
        return jsonify({"error": str(exc)}), 502


@app.post("/api/usermems/<int:slot>/import")
def api_usermem_import(slot: int) -> tuple[Response, int] | Response:
    if not 1 <= slot <= 999:
        return jsonify({"error": "slot must be 1..999"}), 400
    file = request.files.get("file")
    if file is None:
        return jsonify({"error": "file is required"}), 400
    raw = file.read()
    if not raw:
        return jsonify({"error": "uploaded .mem is empty"}), 400
    name = (request.form.get("name") or "").strip()[:12]
    try:
        c = _get_cmd_client()
        c.store_user_mem(slot, raw)
        if name:
            c.set_name(0, slot, name)
        return jsonify({"ok": True, "slot": slot, "bytes": len(raw)})
    except Exception as exc:
        return jsonify({"error": str(exc)}), 502


@app.get("/api/usermems/<int:slot>/inspect")
def api_usermem_inspect(slot: int) -> tuple[Response, int] | Response:
    if not 1 <= slot <= 999:
        return jsonify({"error": "slot must be 1..999"}), 400
    try:
        raw = _get_cmd_client().get_user_mem(slot)
        info = parse_user_mem(raw)
        info["slot"] = slot
        return jsonify(info)
    except Exception as exc:
        return jsonify({"error": str(exc)}), 502


@app.post("/api/usermems/action")
def api_usermem_action() -> tuple[Response, int] | Response:
    data = request.get_json(force=True)
    act = str(data.get("action", "")).lower()
    c = _get_client()
    if act == "save_system":
        c.user_mem_action(1000, 2)
        return jsonify({"ok": True, "slot": 1000, "action": act})
    if act == "factory_default":
        c.user_mem_action(0xFFFFFFFF, 1)
        return jsonify({"ok": True, "slot": 0xFFFFFFFF, "action": act})
    slot = int(data["slot"])
    if not 1 <= slot <= 99:
        return jsonify({"error": "slot must be 1..99"}), 400
    act_map = {"load": 1, "store": 2, "delete": 3}
    if act not in act_map:
        return jsonify({"error": f"unknown usermem action: {act}"}), 400
    c.user_mem_action(slot, act_map[act])
    return jsonify({"ok": True, "slot": slot, "action": act})


@app.post("/api/chroma-auto")
def api_chroma_auto() -> tuple[Response, int] | Response:
    data = request.get_json(force=True)
    keyer = int(data.get("keyer", 0))
    if keyer not in (0, 1):
        return jsonify({"error": "keyer must be 0 or 1"}), 400
    try:
        _get_cmd_client().chroma_keyer_auto(keyer)
        return jsonify({"ok": True, "keyer": keyer})
    except Exception as exc:
        return jsonify({"error": str(exc)}), 502


@app.get("/api/input-names")
def api_input_names_get() -> tuple[Response, int] | Response:
    idx = int(request.args.get("idx", 0))
    if not 0 <= idx <= 999:
        return jsonify({"error": "idx must be 0..999"}), 400
    try:
        cmd_c = _get_cmd_client()
        names = cmd_c.get_input_names(idx)
        live_names: list[str] = []
        if idx == 0:
            try:
                live_names = cmd_c.get_all_live_input_names(4)
                for i, nm in enumerate(live_names):
                    if nm and i < len(names):
                        names[i] = nm
            except Exception:
                live_names = []
        return jsonify({"idx": idx, "names": names, "live_names": live_names})
    except Exception as exc:
        return jsonify({"error": str(exc)}), 502


@app.post("/api/input-names")
def api_input_names_set() -> tuple[Response, int] | Response:
    data = request.get_json(force=True)
    idx = int(data.get("idx", 0))
    if not 0 <= idx <= 999:
        return jsonify({"error": "idx must be 0..999"}), 400
    names = [str(x)[:16] for x in data.get("names", [])]
    if not names:
        return jsonify({"error": "names list required"}), 400
    try:
        cmd_c = _get_cmd_client()
        if idx == 0:
            for i in range(1, min(5, len(names) + 1)):
                cmd_c.set_live_input_name(i, names[i - 1][:15])
        cmd_c.store_input_names(names, idx)
        if data.get("save_system"):
            _get_client().user_mem_action(1000, 2)
        return jsonify({"ok": True, "idx": idx, "names": names[:16], "live_updated": idx == 0})
    except Exception as exc:
        return jsonify({"error": str(exc)}), 502


@app.get("/api/clips/<int:slot>/thumb.png")
def api_clip_thumb(slot: int) -> tuple[Response, int] | Response:
    if not 1 <= slot <= 999:
        return jsonify({"error": "slot must be 1..999"}), 400
    try:
        mini = _get_cmd_client().get_mini_pic(2, slot)
        png = decode_mini_to_png(mini)
        return Response(png, mimetype="image/png", headers={"Cache-Control": "no-store"})
    except Exception as exc:
        return jsonify({"error": str(exc)}), 502


@app.get("/api/clips/<int:slot>/name")
def api_clip_name(slot: int) -> tuple[Response, int] | Response:
    if not 1 <= slot <= 999:
        return jsonify({"error": "slot must be 1..999"}), 400
    try:
        name = _get_cmd_client().get_name(2, slot)
        return jsonify({"slot": slot, "name": name})
    except Exception as exc:
        return jsonify({"error": str(exc)}), 502


@app.get("/api/discover")
def api_discover() -> Response:
    target = client.ip if client is not None else "10.10.10.92"
    switchers = discover_switchers(timeout=1.5, target_ip=target)
    return jsonify({"switchers": switchers})


@app.post("/api/menu-cmd")
def api_menu_cmd() -> tuple[Response, int] | Response:
    data = request.get_json(force=True)
    menu_cmd = int(data["cmd"])
    try:
        _get_cmd_client().send_menu_command(menu_cmd)
        return jsonify({"ok": True, "cmd": menu_cmd})
    except Exception as exc:
        return jsonify({"error": str(exc)}), 502


def main() -> None:
    global client, cmd_client
    parser = argparse.ArgumentParser(description="Flask Web Remote for Datavideo SE-650")
    parser.add_argument("--ip", default="10.10.10.92", help="SE-650 IP (default: 10.10.10.92)")
    parser.add_argument("--host", default="0.0.0.0", help="Bind host (default: 0.0.0.0)")
    parser.add_argument("--port", type=int, default=5050, help="HTTP port (default: 5050)")
    args = parser.parse_args()

    client = SE650Client(ip=args.ip)
    client.start()
    cmd_client = SE650CommandClient(
        ip=args.ip,
        cmd_port_getter=lambda: client.get_snapshot().get("cmd_port") if client else None,
    )
    app.run(host=args.host, port=args.port, threaded=True, use_reloader=False)


if __name__ == "__main__":
    main()
