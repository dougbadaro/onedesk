"""Summarize OneDesk video and remote-control diagnostic CSVs."""

import argparse
import csv
from collections import Counter, defaultdict
from pathlib import Path
from statistics import mean, median


def p95(values):
    values = sorted(values)
    return values[(len(values) * 95 + 99) // 100 - 1]


def numbers(rows, field):
    values = [int(row[field]) for row in rows if row[field] not in ("", "-1")]
    return None if not values else (mean(values), p95(values))


def show_pipeline(path, rows):
    print(f"\n{path.name} | {len(rows)} amostras do transmissor")
    groups = defaultdict(list)
    for row in rows:
        groups[row["backend"]].append(row)
    for kind, group in groups.items():
        name = {"0": "Atualização", "1": "DXGI", "2": "GDI", "3": "WGC"}.get(kind, kind)
        print(f"{name} ({len(group)} quadros)")
        for field, label in [
            ("acquire_wait_us", "Aquisição (inclui espera)"),
            ("frame_age_us", "Fila antes da preparação"),
            ("prepare_us", "Preparação"),
            ("enqueue_us", "Escrita e despesas locais"),
            ("marker_paint_us", "Até desenhar o marcador"),
            ("rtt_us", "RTT"),
        ]:
            values = [int(r[field]) / 1000 for r in group if r.get(field)
                      and (field not in ("marker_paint_us", "rtt_us") or int(r[field]) > 0)]
            if values:
                print(f"  {label} em ms | média {mean(values):.2f}, p95 {p95(values):.2f}")
        for field in ("bytes", "pending_bytes", "limit_bytes"):
            avg, tail = numbers(group, field)
            print(f"  {field} | média {avg:.0f} B, p95 {tail} B")
    # Path counters are cumulative. Ignore resets and out-of-order datagrams.
    sent = lost = 0
    ordered = sorted(rows, key=lambda r: int(r["sequence"]))
    for a, b in zip(ordered, ordered[1:]):
        if a["ip_version"] != b["ip_version"]:
            continue
        ds = int(b["sent_packets"]) - int(a["sent_packets"])
        dl = int(b["lost_packets"]) - int(a["lost_packets"])
        if ds >= 0 and dl >= 0:
            sent += ds
            lost += dl
    if sent:
        print(f"Perda estimada no intervalo | {lost}/{sent} pacotes ({100*lost/sent:.2f}%)")


def show(path):
    with path.open(encoding="utf-8-sig", newline="") as file:
        rows = list(csv.DictReader(file))
    if rows and {"sequence", "backend", "acquire_wait_us"}.issubset(rows[0]):
        show_pipeline(path, rows)
        return
    if rows and {"event_id", "result", "input_ack_us", "input_to_visual_us"}.issubset(rows[0]):
        show_input(path, rows)
        return
    if not rows or not {"type", "elapsed_ms", "sequence", "codec", "integrity"}.issubset(rows[0]):
        raise ValueError("O CSV não contém medições do OneDesk.")

    frames = [row for row in rows if row["type"] == "frame"]
    windows = [row for row in rows if row["type"] == "window"]
    codecs = Counter(row["codec"] for row in frames)
    sizes = Counter((row["width"], row["height"]) for row in frames)
    routes = Counter({"1": "direta", "2": "relay"}.get(row["route"], "indefinida") for row in frames)
    verified = sum(row["integrity"] == "crc32_ok" for row in frames)
    print(f"\n{path.name} | {len(frames)} quadros, {len(windows)} janelas")
    print(f"Rotas: {dict(routes)} | quadros por formato: {dict(codecs)}")
    print(f"Resoluções: {', '.join(f'{w}×{h} ({n})' for (w, h), n in sizes.items())}")
    print(f"Quadros nativos com CRC conferido: {verified}")
    if len(frames) > 1:
        elapsed_ms = int(frames[-1]["elapsed_ms"]) - int(frames[0]["elapsed_ms"])
        if elapsed_ms > 0:
            print(f"Ritmo de quadros recebidos: {(len(frames) - 1) * 1000 / elapsed_ms:.1f}/s")
            payload = sum(int(row["bytes"]) for row in frames[1:])
            print(f"Tráfego de vídeo recebido: {payload * 8 / elapsed_ms / 1000:.2f} Mbit/s")
    by_profile = defaultdict(list)
    for row in frames:
        by_profile[row["requested_profile"]].append(row)
    for profile, group in by_profile.items():
        sizes = [int(row["bytes"]) for row in group]
        print(f"Perfil solicitado {profile}: {len(group)} quadros, média {mean(sizes):.0f} B")
    for name, field in [
        ("Rede de ida e volta nas janelas", "rtt_ms"),
        ("Preparação no PC nas janelas", "prepare_ms"),
    ]:
        result = numbers(windows, field)
        if result:
            print(f"{name}: média {result[0]:.1f} ms, p95 {result[1]} ms")
    for name, field in [
        ("Espera de leitura + decodificação", "read_decode_us"),
        ("Decodificação e reconstrução", "decode_us"),
        ("Desenho no receptor", "submit_us"),
    ]:
        result = numbers(frames, field)
        if result:
            print(f"{name}: média {result[0] / 1000:.2f} ms, p95 {result[1] / 1000:.2f} ms")
    if windows:
        count = sum(int(row["window_frames"]) for row in windows)
        if count:
            weighted = sum(int(row["window_frames"]) * int(row["ack_mean_ms"]) for row in windows)
            worst_window = max(int(row["ack_p95_ms"]) for row in windows)
            print(f"Captura até ACK: média ponderada {weighted / count:.1f} ms ({count} amostras); "
                  f"maior p95 por janela {worst_window} ms")


def show_input(path, rows):
    print(f"\n{path.name} | {len(rows)} eventos de controle")
    print(f"Eventos: {dict(Counter(row['event'] for row in rows))}")
    print(f"Resultados: {dict(Counter(row['result'] for row in rows))}")
    rows = [row for row in rows if row["event"] != "warmup"]
    groups = defaultdict(list)
    for row in rows:
        if row["result"] == "visual" and row.get("input_to_visual_us"):
            route = {"1": "direta", "2": "relay"}.get(row.get("route"), "indefinida")
            capture = {"1": "DXGI", "2": "GDI", "DXGI": "DXGI", "GDI": "GDI", "WGC": "WGC", "3": "WGC"}.get(row.get("capture_backend"), "indefinida")
            groups[route, capture].append(int(row["input_to_visual_us"]) / 1000)
    for (route, capture), values in sorted(groups.items()):
        within = sum(v <= 20 for v in values)
        print(f"Comando até envio à janela ({route}, {capture}) | média {mean(values):.2f} ms, "
              f"p95 {p95(values):.2f} ms, até 20 ms em {within}/{len(values)} amostras. "
              "Não inclui a espera pelo monitor.")
    for label, key in [
        ("Entrada até confirmação", "input_ack_us"),
        ("Processamento no transmissor", "host_apply_us"),
        ("Comando até envio do quadro para exibição", "input_to_visual_us"),
        ("Fila de entrada no visualizador", "viewer_queue_us"),
        ("Entrada recebida até captura no PC remoto", "host_capture_us"),
        ("Captura até envio à janela (estimativa)", "capture_to_view_estimate_us"),
    ]:
        values = [int(row[key]) / 1000 for row in rows if row.get(key) and row["result"] in ("applied", "visual")]
        if values:
            print(f"{label}: média {mean(values):.2f} ms, p50 {median(values):.2f} ms, "
                  f"p95 {p95(values):.2f} ms, máximo {max(values):.2f} ms ({len(values)} amostras)")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reports", type=Path, nargs="+")
    args = parser.parse_args()
    for path in args.reports:
        try:
            show(path)
        except (OSError, ValueError, KeyError) as error:
            parser.exit(1, f"{path}: {error}\n")


if __name__ == "__main__":
    main()
