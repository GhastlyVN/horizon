"""Experimental Horizon launcher core: signed Ely.by Nightly, Ely.by login, registry add-ons."""
import base64, hashlib, json, os, pathlib, re, shutil, subprocess, urllib.request, uuid, zipfile
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

CHANNEL = "https://github.com/GhastlyVN/horizon/releases/download/elyby-nightly/"
ASSET = "horizon-windows-x64.zip"
KEYS = ("MU4oiIQcCxkZvbwSjjXs7SySCuM6ywRQ3nGaJYZG0gw=", "9Cc/GAOZsMlocIwykn4s/JxLAuzLkRU84pArMGuSbk4=")
INDEX = "https://horizon-rust.github.io/horizon-mods/index.json"
MANIFEST = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"
FOLDERS = {"mod": "horizon-mods", "resourcepack": "resourcepacks", "shader": "shaderpacks"}
ROOT = pathlib.Path(os.environ.get("LOCALAPPDATA", pathlib.Path.home())) / "HorizonNext"
GAME_DIR = ROOT / "game"


def fetch(url):
    if not url.startswith("https://"):
        raise ValueError(f"Chỉ tải qua HTTPS: {url}")
    request = urllib.request.Request(url, headers={"User-Agent": "horizon-next"})
    with urllib.request.urlopen(request, timeout=60) as response:
        return response.read()


def signed_digest(sums, signature, keys=KEYS):
    """Return the zip's SHA-256 only if a trusted key signed this checksum list."""
    message = b"horizon release elyby-nightly\n" + sums
    for key in keys:
        try:
            Ed25519PublicKey.from_public_bytes(base64.b64decode(key)).verify(base64.b64decode(signature), message)
        except Exception:
            continue
        for line in sums.decode().splitlines():
            digest, _, name = line.partition("  ")
            if name == ASSET:
                return digest
    raise ValueError("Chữ ký bản Nightly không hợp lệ")


def safe_extract(archive, destination):
    root = destination.resolve()
    with zipfile.ZipFile(archive) as source:
        for name in source.namelist():
            if not (root / name).resolve().is_relative_to(root):
                raise ValueError(f"Đường dẫn không an toàn trong zip: {name}")
        source.extractall(root)


def install(log=print):
    """Download, verify and unpack the current Nightly. Returns its folder."""
    digest = signed_digest(fetch(CHANNEL + "SHA256SUMS"), fetch(CHANNEL + "SHA256SUMS.sig"))
    folder = ROOT / "versions" / digest[:16]
    game = folder / "horizon-windows-x64"
    if (folder / ".complete").exists():
        return game
    log("Đang tải bản Nightly...")
    data = fetch(CHANNEL + ASSET)
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError("File tải về sai SHA-256")
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True)
    (folder / ASSET).write_bytes(data)
    safe_extract(folder / ASSET, folder)
    (folder / ASSET).unlink()
    (folder / ".complete").touch()
    return game


def prepare(game, minecraft_dir="", log=print):
    """Build game resources from the player's own Minecraft, once per version."""
    if (game / ".prepared").exists():
        return
    version = re.search(r"Java Edition (\d+(?:\.\d+)+)", (game / "PLAY.txt").read_text("utf-8"))[1]
    entry = next(v for v in json.loads(fetch(MANIFEST))["versions"] if v["id"] == version)
    server = json.loads(fetch(entry["url"]))["downloads"]["server"]
    data = fetch(server["url"])
    if hashlib.sha1(data).hexdigest() != server["sha1"]:
        raise ValueError("server.jar sai SHA-1")
    jar = game / "server.jar"
    jar.write_bytes(data)
    extra = ["--minecraft-dir", minecraft_dir] if minecraft_dir else []
    tool = str(game / "horizon-prepare.exe")
    log("Đang chuẩn bị tài nguyên (lần đầu khá lâu)...")
    subprocess.run([tool, "--prepare", "--server-jar", str(jar), *extra], cwd=game, check=True)
    subprocess.run([tool, "sounds", *extra], cwd=game, check=False)
    (game / ".prepared").touch()


def ely_login(user, password):
    """Ely.by password login (append :123456 for 2FA). The password is never stored."""
    body = {"username": user, "password": password, "clientToken": uuid.uuid4().hex, "requestUser": False}
    request = urllib.request.Request("https://authserver.ely.by/auth/authenticate",
                                     json.dumps(body).encode(), {"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=30) as response:
        reply = json.load(response)
    profile = reply["selectedProfile"]
    return {"name": profile["name"], "uuid": profile["id"], "access_token": reply["accessToken"], "user_type": "elyby"}


def play(game, session):
    GAME_DIR.mkdir(parents=True, exist_ok=True)
    command = [str(game / "horizon-client.exe"), "--game-dir", str(GAME_DIR), "--session-stdin"]
    process = subprocess.Popen(command, cwd=game, stdin=subprocess.PIPE)
    process.stdin.write(json.dumps(session).encode())
    process.stdin.close()


def catalog():
    """Registry projects this launcher can install."""
    return [p for p in json.loads(fetch(INDEX))["projects"] if p["kind"] in FOLDERS and p["versions"]]


def add_content(project):
    version = max(project["versions"], key=lambda v: v["published"])
    info = version["file"]
    name = pathlib.PurePosixPath(info["name"]).name
    if name != info["name"] or "\\" in name or ":" in name or name in ("", ".", ".."):
        raise ValueError(f"Tên file không an toàn: {info['name']}")
    data = fetch(info["url"])
    if len(data) != info["size"] or hashlib.sha256(data).hexdigest() != info["sha256"]:
        raise ValueError("File add-on sai kích thước hoặc SHA-256")
    folder = GAME_DIR / FOLDERS[project["kind"]]
    folder.mkdir(parents=True, exist_ok=True)
    (folder / name).write_bytes(data)
    return f"{name} (cho game {version.get('game', '?')})"
