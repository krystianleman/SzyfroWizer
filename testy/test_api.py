# API dla LLM: `szw mcp` i `szw api`, w konsoli i w prawdziwym oknie (test_okno: na widocznym pulpicie, bo na ukrytym WebView2 nie rusza).
# Użycie: py -3.12 test_api.py szw.exe [nazwa testu...]
import hashlib, json, os, queue, secrets, shutil, subprocess, sys, tempfile, threading, time
from pathlib import Path
import wersja  # dołącza też sprzątanie procesów

SZW = Path(sys.argv[1]).resolve()
R = Path(tempfile.gettempdir()) / 'szw_testy/api' / str(os.getpid())
UKRYTE = 0x08000000
HASLO = 'Proba-' + secrets.token_hex(8)


def srodowisko(f, **e):
    return {**os.environ, 'SZW_DANE': str(f / 'konto'), 'SZW_POTOK': f'{os.getpid()}-{f.name}', 'SZW_BEZ_USTEPOWANIA': '1', 'PROBA_HASLO': HASLO, **e}


class Mcp:
    def __init__(s, f, exe=SZW, nowy=True, **e):
        s.p = subprocess.Popen([exe, 'mcp'], stdin=subprocess.PIPE, stdout=subprocess.PIPE, creationflags=UKRYTE, env=srodowisko(f, **e), cwd=f)
        s.nr, s.nowy, s.odp, s.wszystko = 0, nowy, {}, []
        s.zm = threading.Condition()
        threading.Thread(target=s._czytaj, daemon=True).start()

    def _czytaj(s):
        for w in s.p.stdout:
            v = json.loads(w)
            assert v['jsonrpc'] == '2.0'
            with s.zm:
                s.wszystko.append(w.decode('utf-8'))
                s.odp[v['id']] = v
                s.zm.notify_all()

    def slij(s, metoda, **p):
        s.nr += 1
        if s.nowy:
            p['_meta'] = {'io.modelcontextprotocol/protocolVersion': '2026-07-28', 'io.modelcontextprotocol/clientCapabilities': {}}
        s.p.stdin.write((json.dumps({'jsonrpc': '2.0', 'id': s.nr, 'method': metoda, 'params': p}, ensure_ascii=False) + '\n').encode('utf-8'))
        s.p.stdin.flush()
        return s.nr

    def wez(s, nr, t=180):
        with s.zm:
            assert s.zm.wait_for(lambda: nr in s.odp, t), f'brak odpowiedzi {nr}'
            return s.odp[nr]

    def pytaj(s, metoda, **p):
        return s.wez(s.slij(metoda, **p))

    def wolaj(s, narz, blad=False, **a):
        w = s.pytaj('tools/call', name=narz, arguments=a)['result']
        t = w['content'][0]['text']
        assert w['isError'] == blad, f'{narz} {a}: {t[:600]}'
        return t if blad else json.loads(t)

    def koniec(s):
        s.p.stdin.close()
        assert s.p.wait(15) == 0


def dane(f, mb=1):
    d = f / 'dane'
    (d / 'pod').mkdir(parents=True)
    (d / 'zażółć.txt').write_text('zażółć gęślą jaźń\n' * 5000, 'utf-8')
    for i in range(mb):
        (d / f'pod/los{i}.bin').write_bytes(os.urandom(1 << 20))
    return d


def sumy(d):
    return {str(p.relative_to(d)): hashlib.sha256(p.read_bytes()).hexdigest() for p in d.rglob('*') if p.is_file()}


def nie_ma_hasla(m, f):
    assert not any(HASLO in w for w in m.wszystko), 'hasło w odpowiedzi'
    for p in (f / 'konto').rglob('*'):
        # blokad (.lock) działającego silnika nie da się czytać i nic w nich nie ma
        assert not p.is_file() or p.suffix == '.lock' or HASLO.encode() not in p.read_bytes(), f'hasło w {p}'


def obieg(m, f, gdzie):
    """Pakowanie z szyfrem, spis, sprawdzenie, rozpakowanie i zgodność sum: to samo w konsoli i w oknie."""
    d = dane(f)
    a = str(f / 'a.szw')
    w = m.wolaj('spakuj', cel=a, wejscie=[str(d)], szyfr='xchacha20', haslo_env='PROBA_HASLO', poziom=3, czekaj_s=120, gdzie=gdzie)
    assert w['stan'] == 'gotowe' and w['id'].startswith('api-') and Path(a).is_file(), w
    assert 'hasł' in m.wolaj('lista', True, archiwum=a, gdzie=gdzie).lower()
    s = m.wolaj('lista', archiwum=a, haslo_env='PROBA_HASLO', gdzie=gdzie, ile=1, szukaj='ZAŻÓŁĆ')
    assert s['plikow'] == 1 and s['pozycje'][0]['nazwa'].endswith('zażółć.txt') and s['info']['zaszyfrowane'], s
    assert m.wolaj('sprawdz', archiwum=a, haslo=HASLO, czekaj_s=120, gdzie=gdzie)['wynik']['stan'] == 'dobre'
    m.wolaj('hasla', co='dodaj', nazwa='próbne', haslo_env='PROBA_HASLO', gdzie=gdzie)
    assert m.wolaj('rozpakuj', archiwum=a, cel=str(f / 'wy'), haslo_nazwa='próbne', czekaj_s=120, gdzie=gdzie)['stan'] == 'gotowe'
    assert sumy(f / 'wy/dane') == sumy(d)
    z = m.wolaj('zadania', gdzie=gdzie)
    assert not z['zadania'] and [x['stan'] for x in z['skonczone']] == ['gotowe'] * 3, z
    nie_ma_hasla(m, f)
    return a, d


def sterowanie(m, f, gdzie):
    """Pauza, wznowienie i anulowanie zadania, na które nikt nie czeka."""
    d = f / 'duze'
    d.mkdir()
    for i in range(12):
        (d / f'{i}.bin').write_bytes(os.urandom(4 << 20) * 2)
    id = m.wolaj('spakuj', cel=str(f / 'd.szw'), wejscie=[str(d)], poziom=11, czekaj_s=0, gdzie=gdzie)['id']
    assert m.wolaj('zadania', co='pauza', id=id, gdzie=gdzie)['stan'] == 'pauza'
    time.sleep(1)
    a, b = [m.wolaj('zadania', id=id, gdzie=gdzie).get('zrobione', 0) for _ in range(2)]
    assert m.wolaj('zadania', co='wznow', id=id, gdzie=gdzie)['stan'] in ('trwa', 'czeka')
    m.wolaj('zadania', co='anuluj', id=id, gdzie=gdzie)
    assert m.wolaj('zadania', co='czekaj', id=id, czekaj_s=60, gdzie=gdzie)['stan'] == 'anulowane'
    assert 'nie trwa' in m.wolaj('zadania', True, co='pauza', id=id, gdzie=gdzie)
    assert not (f / 'd.szw').exists()


def test_protokol(f):
    m = Mcp(f)
    w = m.pytaj('server/discover')['result']
    assert w['supportedVersions'] == ['2026-07-28'] and w['resultType'] == 'complete' and w['capabilities'] == {'tools': {}}
    n = m.pytaj('tools/list')['result']['tools']
    assert {x['name'] for x in n} == {'spakuj', 'rozpakuj', 'lista', 'sprawdz', 'napraw', 'prognoza', 'zadania', 'plan', 'harmonogram', 'klucze', 'hasla', 'pokaz'}
    for x in n:
        assert x['inputSchema']['type'] == 'object' and set(x['inputSchema']['required']) <= set(x['inputSchema']['properties'])
    assert m.pytaj('nie/ma')['error']['code'] == -32601
    assert m.pytaj('tools/call', name='nie_ma')['error']['code'] == -32602
    m.p.stdin.write(b'to nie json\n' + json.dumps({'jsonrpc': '2.0', 'id': 'v', 'method': 'tools/list', 'params': {'_meta': {'io.modelcontextprotocol/protocolVersion': '1900-01-01'}}}).encode() + b'\n')
    m.p.stdin.flush()
    assert m.wez('v')['error']['code'] == -32022 and m.wez(None)['error']['code'] == -32700
    m.koniec()
    # starszy klient: uścisk dłoni i odpowiedzi bez nowych pól
    m = Mcp(f, nowy=False)
    w = m.pytaj('initialize', protocolVersion='2025-06-18', capabilities={}, clientInfo={'name': 't', 'version': '1'})['result']
    assert w['protocolVersion'] == '2025-06-18' and w['serverInfo']['version'] == wersja.NUMER
    m.p.stdin.write(b'{"jsonrpc":"2.0","method":"notifications/initialized"}\n')
    assert 'resultType' not in m.pytaj('tools/list')['result'] and m.pytaj('ping')['result'] == {}
    assert len(m.wszystko) == 3, 'powiadomienie nie ma odpowiedzi'
    m.koniec()


def test_konsola_obieg(f):
    m = Mcp(f)
    a, d = obieg(m, f, 'konsola')
    m.wolaj('klucze', co='dodaj_zamek', archiwum=a, haslo_env='PROBA_HASLO', nowe_haslo='drugie-' + HASLO, czekaj_s=60)
    k = m.wolaj('klucze', co='nowa_para', plik=str(f / 'k.szwklucz'))
    assert Path(k['publiczny']).is_file()
    w = m.wolaj('spakuj', cel=str(f / 'k.szw'), wejscie=[str(d)], szyfr='aegis', klucze=[k['publiczny']], turbo=True, czekaj_s=60)
    assert m.wolaj('sprawdz', archiwum=str(f / 'k.szw'), klucz=k['prywatny'], czekaj_s=60)['wynik']['stan'] == 'dobre'
    p = m.wolaj('prognoza', wejscie=[str(d)], czekaj_s=170)
    assert p['stan'] == 'gotowe' and len(p['wynik']['poziomy']) > 5, p
    assert m.wolaj('napraw', archiwum=a, cel=str(f / 'nap.szw'), czekaj_s=60)['stan'] == 'gotowe'
    m.koniec()


def test_konsola_sterowanie(f):
    m = Mcp(f)
    sterowanie(m, f, 'konsola')
    w = m.wolaj('plan', co='przerwa', wznow_za_minut=30)
    assert w['przerwa'] or w['plan'], w
    assert not m.wolaj('plan', co='wznow')['przerwa']
    m.wolaj('plan', co='przerwa', za_minut=60)
    assert m.wolaj('plan')['plan']['co'] == 'przerwa' and not m.wolaj('plan', co='odwolaj')['plan']
    m.koniec()


def test_zgody(f):
    m = Mcp(f)
    d = dane(f)
    a = f / 'a.zip'
    a.write_bytes(b'nie ruszaj')
    assert 'Zapytaj' in m.wolaj('spakuj', True, cel=str(a), wejscie=[str(d)], format='zip')
    assert a.read_bytes() == b'nie ruszaj'
    assert 'Zapytaj' in m.wolaj('spakuj', True, cel=str(f / 'b.szw'), wejscie=[str(d)], do_kosza=True) and d.exists()
    assert 'nie pozwolił' in m.wolaj('plan', True, co='wylacz', potwierdzam=True) and not m.wolaj('plan')['plan']
    assert 'Zapytaj' in m.wolaj('hasla', True, co='usun', id='1')
    assert 'nieznane pole' in m.wolaj('hasla', True, co='lista', pokaz=True)
    assert 'zmiennej' in m.wolaj('sprawdz', True, archiwum=str(a), haslo_env='NIE_MA_TAKIEJ')
    (f / 'konto').mkdir(exist_ok=True)
    (f / 'konto/api.json').write_text('{"nadpisywanie": false, "okno": false}')
    assert 'nie pozwolił' in m.wolaj('spakuj', True, cel=str(a), wejscie=[str(d)], format='zip', potwierdzam=True)
    assert 'wyłączył' in m.wolaj('zadania', True, gdzie='okno')
    (f / 'konto/api.json').write_text('zepsuty')
    assert 'nie pozwolił' in m.wolaj('spakuj', True, cel=str(f / 'b.szw'), wejscie=[str(d)], do_kosza=True, potwierdzam=True)
    (f / 'konto/api.json').unlink()
    assert m.wolaj('spakuj', cel=str(a), wejscie=[str(d)], format='zip', potwierdzam=True, czekaj_s=60)['stan'] == 'gotowe'
    assert a.read_bytes()[:2] == b'PK'
    m.koniec()


def test_rozlaczenie_konsoli(f):
    """Rozłączony LLM: zaczęte zadanie się kończy, a potem nie zostaje żaden proces."""
    m = Mcp(f)
    d = dane(f, 40)
    m.wolaj('spakuj', cel=str(f / 'a.szw'), wejscie=[str(d)], poziom=5, czekaj_s=0)
    silnik = subprocess.run(['powershell', '-NoProfile', '-c', f'''(Get-CimInstance Win32_Process -Filter "ParentProcessId={m.p.pid} and Name='szw.exe'").ProcessId'''], capture_output=True, text=True).stdout.split()
    assert len(silnik) == 1, silnik
    m.koniec()
    kon = time.time() + 90
    while silnik[0] in subprocess.run(['tasklist', '/fi', f'pid eq {silnik[0]}', '/nh', '/fo', 'csv'], capture_output=True, text=True, errors='replace').stdout:
        assert time.time() < kon, 'silnik został'
        time.sleep(0.3)
    assert (f / 'a.szw').is_file() and not list(f.glob('.szw_*'))


def test_jedno_polecenie(f):
    def api(*a, we=None):
        r = subprocess.run([SZW, 'api', *a], input=we, capture_output=True, env=srodowisko(f), cwd=f, creationflags=UKRYTE, timeout=120)
        return r.returncode, json.loads(r.stdout)
    kod, o = api()
    assert kod == 0 and len(o['narzedzia']) == 12 and o['mcp']['args'] == ['mcp']
    d = dane(f)
    # ścieżki względne liczą się od folderu wywołania; bez czekaj_s polecenie czeka do końca
    kod, w = api('spakuj', '-', we='\ufeff'.encode() + json.dumps({'cel': 'x.7z', 'wejscie': ['dane'], 'format': '7z', 'czekaj_s': 0}).encode())
    assert kod == 0 and w['wynik']['stan'] == 'gotowe' and (f / 'x.7z').is_file(), w
    (f / 'arg.json').write_text(json.dumps({'archiwum': 'x.7z', 'ile': 0}), 'utf-8')
    kod, w = api('lista', '@arg.json')
    assert kod == 0 and w['wynik']['plikow'] == len(sumy(d)) and w['wynik']['pozycje'] == []
    kod, w = api('lista', '{"archiwum": "nie_ma.7z"}')
    assert kod == 1 and not w['ok'] and w['blad']


def test_okno(f):
    """Prawdziwe okno: `szw mcp` samo je otwiera, a po rozłączeniu LLM okno i zadanie zostają."""
    prog = f / 'program'
    shutil.copytree(SZW.parent, prog)
    (prog / 'dane').mkdir(exist_ok=True)
    m = Mcp(f, prog / 'szw.exe')
    okno = None
    try:
        m.wolaj('zadania', gdzie='okno')
        spis = subprocess.run(['powershell', '-NoProfile', '-c', f"Get-Process SzyfroWizer | ? Path -eq '{prog / 'SzyfroWizer.exe'}' | % Id"], capture_output=True, text=True).stdout.split()
        assert len(spis) == 1, spis
        okno = int(spis[0])
        a, d = obieg(m, f, 'okno')
        sterowanie(m, f, 'okno')
        assert m.wolaj('pokaz', sciezki=[str(d)])['pokazane']
        assert 'nie ma pliku' in m.wolaj('pokaz', True, sciezki=[str(f / 'brak')])
        id = m.wolaj('spakuj', cel=str(f / 'po.szw'), wejscie=[str(f / 'duze')], poziom=6, czekaj_s=0, gdzie='okno')['id']
        m.koniec()
        # drugi LLM trafia do tego samego okna i widzi zadanie pierwszego
        m = Mcp(f, prog / 'szw.exe')
        assert m.wolaj('zadania', co='czekaj', id=id, czekaj_s=120, gdzie='okno')['stan'] == 'gotowe'
        assert (f / 'po.szw').is_file()
        nie_ma_hasla(m, f)
        m.koniec()
        time.sleep(1)
        assert str(okno) in subprocess.run(['tasklist', '/fi', f'pid eq {okno}', '/nh', '/fo', 'csv'], capture_output=True, text=True, errors='replace').stdout, 'okno zniknęło razem z LLM'
    finally:
        if okno:
            subprocess.run(['taskkill', '/f', '/t', '/pid', str(okno)], capture_output=True)


if __name__ == '__main__':
    zle = 0
    for n, t in [(n, t) for n, t in list(globals().items()) if n.startswith('test_') and (not sys.argv[2:] or n in sys.argv[2:])]:
        f = R / n
        f.mkdir(parents=True)
        od = time.time()
        try:
            t(f)
            print(f'PASS {n} ({time.time() - od:.1f} s)', flush=True)
            shutil.rmtree(f, ignore_errors=True)
        except Exception:
            import traceback
            zle += 1
            print(f'FAIL {n} (pliki: {f})', flush=True)
            traceback.print_exc()
    sys.exit(zle != 0)
