# Przerywanie i wznawianie na prawdziwym szw.exe: zabicie procesu, zamykanie Windows (same komunikaty), plan, zniknięty dysk.
# Użycie: py -3.12 testy\test_wznow.py [szw.exe] [nazwa_testu...]. Komputer nigdy nie jest wyłączany: SZW_WYLACZ_ATRAPA.
import ctypes, inspect, msvcrt, os, random, shutil, string, subprocess, sys, time, traceback
from ctypes import wintypes
from pathlib import Path
import test_cli as c
from test_cli import Serwer, js, odcisk, szw

U = ctypes.WinDLL('user32', use_last_error=True)
U.SendMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
U.FindWindowExW.argtypes = [wintypes.HWND, wintypes.HWND, wintypes.LPCWSTR, wintypes.LPCWSTR]
U.FindWindowExW.restype = wintypes.HWND
PYTANIE, KONIEC_SESJI = 0x11, 0x16
# małe bloki po kolei: gotowe pojawiają się od początku także na zajętym komputerze
MALE = {'poziom': 7, 'slownik_mb': 4, 'watki': 2}


def duze(f, mb=160, ziarno=1):
    """Tekst, nad którym kompresor pracuje kilkanaście sekund, i trochę małych plików."""
    r = random.Random(ziarno)
    slowa = [''.join(r.choices(string.ascii_lowercase, k=r.randrange(3, 11))) for _ in range(5000)]
    f.mkdir(parents=True)
    for i in range(4):
        with open(f / f'duzy{i}.txt', 'w') as p:
            for _ in range(mb // 4):
                p.write((' '.join(r.choices(slowa, k=140_000)))[:1 << 20])
    for i in range(300):
        (f / f'maly{i}.txt').write_text(f'{i} ' + ' '.join(r.choices(slowa, k=300)))
    return f


def konto(f, n='konto'):
    return {'SZW_DANE': str(f / n), 'SZW_WYLACZ_ATRAPA': str(f / 'atrapa.txt')}


def przejmij(s):
    s.slij({'cmd': 'przejmij'})
    return s.czekaj(lambda w: w['typ'] == 'przejete')['zadania']


def zapisane_bloki(s, id, dziennik, t=300):
    """Czeka, aż dziennik postępu obejmie gotowe bloki."""
    s.czekaj(lambda w: w['typ'] == 'postep' and w['id'] == id and w['wynik_dotad'] > 0, t)
    p0 = next(dziennik.glob('*.dz')).stat().st_size
    kon = time.time() + 180
    while time.time() < kon:
        time.sleep(0.2)
        d = list(dziennik.glob('*.dz'))
        assert d, 'zadanie skończyło się przed przerwaniem: za mało danych w teście'
        if d[0].stat().st_size > p0 + 300:
            return
    raise AssertionError('dziennik postępu nie rośnie')


def zabij(s):
    s.p.kill()
    s.p.wait()


def okno(pid):
    h = None
    while h := U.FindWindowExW(None, h, 'SzyfroWizerSilnik', None):
        p = wintypes.DWORD()
        U.GetWindowThreadProcessId(h, ctypes.byref(p))
        if p.value == pid:
            return h
    raise AssertionError('silnik nie ma okna')


def bez_smieci(f):
    s = [p.name for p in f.rglob('*') if p.name.endswith(('.tmp', '.dz', '.nowy')) or p.name.startswith('.szw_')]
    assert not s, f'zostały pliki robocze: {s}'


def test_zabity_proces(f):
    d = duze(f / 'dane', 100)
    wzor = odcisk(d)
    (f / 'a').mkdir()
    s = Serwer(**konto(f))
    s.slij({'cmd': 'spakuj', 'id': 'z1', 'wejscie': [str(d)], 'cel': str(f / 'a/a.szw'), **MALE, 'szyfr': 'xchacha20', 'haslo': 'TajneHaslo123', 'sila': 0, 'czesci_mb': 20, 'karta': {'opis': 'moja karta'}})
    zapisane_bloki(s, 'z1', f / 'a')
    zabij(s)
    for p in [*(f / 'a').iterdir(), *(f / 'konto').iterdir()]:
        t = p.read_bytes()
        assert b'TajneHaslo123' not in t and 'TajneHaslo123'.encode('utf-16le') not in t and b'duzy0' not in t, f'jawne dane w {p.name}'
    s = Serwer(**konto(f))
    z = przejmij(s)
    assert len(z) == 1 and z[0]['karta'] == {'opis': 'moja karta'} and z[0]['od_miejsca'] and not z[0]['stoi'] and 'TajneHaslo' not in str(z), z
    w = s.koniec(z[0]['id'])
    r = w['wynik']
    assert w['ok'] and r['test'] == 'PASS' and r['wznowione'] > 0 and r['plikow'] == 304 and not r['inne_zrodla'], w
    print(f"    wzięte z gotowych bloków: {r['wznowione'] >> 20} z {r['przed'] >> 20} MB")
    bez_smieci(f / 'a')
    assert przejmij(s) is not None and s.zamknij() == 0
    assert not [p for p in (f / 'konto').iterdir() if p.name.startswith('zadania_')], list((f / 'konto').iterdir())
    szw('rozpakuj', f / 'a/a.szw.001', f / 'wy', '--haslo', 'TajneHaslo123')
    assert odcisk(f / 'wy/dane') == wzor
    # po wznowieniu dane naprawcze też muszą pasować
    assert js('sprawdz', f / 'a/a.szw.001', '--haslo', 'TajneHaslo123')['wynik']['stan'] == 'dobre'


def test_dysk_tymczasowy(f):
    """Archiwum powstaje na innym dysku (E:), po zabiciu silnika rusza od gotowych bloków, a na końcu nie zostają pliki robocze."""
    d = duze(f / 'dane', 100, 5)
    wzor = odcisk(d)
    szybki = Path(os.environ.get('SZW_TEST_TMP') or r'E:\szw_test_tmp')  # inny dysk niż testy
    szybki.mkdir()
    try:
        cel = f / 'a'
        cel.mkdir()
        s = Serwer(**konto(f))
        s.slij({'cmd': 'spakuj', 'id': 'z1', 'wejscie': [str(d)], 'cel': str(cel / 'a.szw'), **MALE, 'tmp_folder': str(szybki)})
        zapisane_bloki(s, 'z1', szybki)
        assert not list(cel.iterdir()), 'w trakcie pakowania dysk docelowy ma być wolny'
        zabij(s)
        s = Serwer(**konto(f))
        w = s.koniec(przejmij(s)[0]['id'])
        assert w['ok'] and w['wynik']['test'] == 'PASS' and w['wynik']['wznowione'] > 0 and not w['wynik'].get('uwaga'), w
        assert [p.name for p in cel.iterdir()] == ['a.szw'] and not list(szybki.iterdir()), (list(cel.iterdir()), list(szybki.iterdir()))
        szw('rozpakuj', cel / 'a.szw', f / 'wy')
        assert odcisk(f / 'wy/dane') == wzor
        # inne formaty, części, szyfrowanie i anulowanie
        maly = {'wejscie': [str(d / f'maly{i}.txt') for i in range(300)], 'tmp_folder': str(szybki)}
        assert s.zrob('z2', 'spakuj', **maly, cel=str(cel / 'b.7z'), format='7z')['ok']
        assert s.zrob('z3', 'zaszyfruj', **maly, cel=str(cel / 'c.szw'), haslo='x', sila=0)['ok']
        assert s.zrob('z4', 'spakuj', wejscie=[str(d)], cel=str(cel / 'd.szw'), poziom=1, czesci_mb=10, tmp_folder=str(szybki))['ok']
        assert (cel / 'd.szw.002').exists() and js('sprawdz', cel / 'd.szw.001')['wynik']['stan'] == 'dobre'
        s.slij({'cmd': 'spakuj', 'id': 'z5', 'wejscie': [str(d)], 'cel': str(cel / 'e.szw'), **MALE, 'tmp_folder': str(szybki)})
        zapisane_bloki(s, 'z5', szybki)
        s.slij({'cmd': 'anuluj', 'id': 'z5'})
        assert not s.koniec('z5')['ok']
        assert not list(szybki.iterdir()) and not (cel / 'e.szw').exists()
        # folder na nieistniejącym dysku: archiwum i tak powstaje, z wyjaśnieniem
        zajete = ctypes.windll.kernel32.GetLogicalDrives()
        lit = next(x for x in 'QRTUWXYZ' if not zajete >> (ord(x) - 65) & 1)
        w = s.zrob('z6', 'spakuj', **{**maly, 'tmp_folder': f'{lit}:\\tmp'}, cel=str(cel / 'f.szw'))
        assert w['ok'] and 'obok archiwum' in w['wynik']['uwaga'], w
        bez_smieci(cel)
        s.zamknij()
        szw('spakuj', cel / 'g.szw', d / 'maly1.txt', '--tmp-folder', szybki)
        assert (cel / 'g.szw').exists() and not list(szybki.iterdir())
    finally:
        shutil.rmtree(szybki, ignore_errors=True)


def test_cudzy_plik_pod_nazwa(f):
    """Zadanie stało, a ktoś zapisał pod jego nazwą inny plik: ten zostaje, archiwum dostaje wolną nazwę."""
    d = duze(f / 'dane', 100, 7)
    wzor = odcisk(d)
    (f / 'a').mkdir()
    s = Serwer(**konto(f))
    s.slij({'cmd': 'spakuj', 'id': 'z1', 'wejscie': [str(d)], 'cel': str(f / 'a/a.szw'), **MALE})
    zapisane_bloki(s, 'z1', f / 'a')
    zabij(s)
    (f / 'a/a.szw').write_bytes(b'cudze dane')
    s = Serwer(**konto(f))
    w = s.koniec(przejmij(s)[0]['id'])
    assert w['ok'] and w['wynik']['plik'].endswith('a (2).szw') and 'inny plik' in w['wynik']['uwaga'], w
    assert (f / 'a/a.szw').read_bytes() == b'cudze dane'
    s.zamknij()
    bez_smieci(f / 'a')
    szw('rozpakuj', f / 'a/a (2).szw', f / 'wy')
    assert odcisk(f / 'wy/dane') == wzor


def test_przerwa_przy_koncu_pliku(f):
    """Przerwa, gdy program liczy skrót ostatniego dużego pliku, nie może udawać udanego rozpakowania."""
    with open(f / 'duzy.bin', 'wb') as p:
        p.truncate(4 << 30)
    szw('spakuj', f / 'a.szw', f / 'duzy.bin', '--poziom', '1')
    s = Serwer(**konto(f))
    s.slij({'cmd': 'rozpakuj', 'id': 'r1', 'archiwum': str(f / 'a.szw'), 'cel': str(f / 'wy')})
    s.czekaj(lambda w: w['typ'] == 'postep' and w['id'] == 'r1' and w['wszystko'] > 0 and w['zrobione'] >= w['wszystko'], 120)
    s.slij({'cmd': 'przerwij_wszystko'})
    w = s.czekaj(lambda w: w['typ'] in ('zawieszone', 'koniec') and w['id'] == 'r1', 60)
    if w['typ'] == 'koniec':
        assert w['ok'] and (f / 'wy/duzy.bin').stat().st_size == 4 << 30, w
        print('    NOT_RUN: plik skończył się przed przerwą')
    else:
        s.slij({'cmd': 'wznow_wszystko'})
        assert s.koniec('r1')['ok'] and (f / 'wy/duzy.bin').stat().st_size == 4 << 30
    s.zamknij()


def test_godzina_w_trakcie_przerwy(f):
    """Godzina wznowienia dołożona do trwającej przerwy działa, a „Wznów” w trakcie zapisu nie blokuje następnego planu."""
    d = duze(f / 'dane', 60, 8)
    s = Serwer(**konto(f))
    s.slij({'cmd': 'spakuj', 'id': 'z1', 'wejscie': [str(d)], 'cel': str(f / 'a.szw'), **MALE})
    s.czekaj(lambda w: w['typ'] == 'postep' and w['wynik_dotad'] > 0, 300)
    s.slij({'cmd': 'plan', 'co': 'przerwa', 'kiedy': 'teraz'})
    s.czekaj(lambda w: w['typ'] == 'przerwa' and w['trwa'], 20)
    s.slij({'cmd': 'wznow_wszystko'})
    s.czekaj(lambda w: w['typ'] == 'przerwa' and not w['trwa'], 20)
    s.slij({'cmd': 'przerwij_wszystko'})
    s.czekaj(lambda w: w['typ'] == 'zapisane', 60)
    s.slij({'cmd': 'plan', 'co': 'przerwa', 'kiedy': 'teraz', 'wznow_o': int(time.time()) + 4})
    s.czekaj(lambda w: w['typ'] == 'przerwa' and w['trwa'] and w['wznow_o'] > 0, 20)
    s.czekaj(lambda w: w['typ'] == 'przerwa' and not w['trwa'], 20)
    assert s.koniec('z1')['ok']
    s.zamknij()


def test_dziennik_uszkodzony(f):
    d = duze(f / 'dane', 100, 2)
    wzor = odcisk(d)
    for i, psuj in enumerate(('uciety', 'zniszczony', 'bez_danych')):
        g = f / psuj
        g.mkdir()
        s = Serwer(**konto(f, f'k{i}'))
        s.slij({'cmd': 'spakuj', 'id': 'z1', 'wejscie': [str(d)], 'cel': str(g / 'a.szw'), **MALE, 'haslo': 'x', 'sila': 0})
        zapisane_bloki(s, 'z1', g)
        zabij(s)
        dz = next(g.glob('*.dz'))
        b = dz.read_bytes()
        if psuj == 'uciety':
            dz.write_bytes(b[:-7])
        elif psuj == 'zniszczony':
            dz.write_bytes(b'x' * len(b))
        else:  # dysk zgubił zawartość archiwum: test odczytu musi to wykryć, a zadanie zacząć od nowa
            t = next(g.glob('*.tmp'))
            t.write_bytes(bytes(t.stat().st_size))
        s = Serwer(**konto(f, f'k{i}'))
        w = s.koniec(przejmij(s)[0]['id'], 240)
        assert w['ok'] and w['wynik']['test'] == 'PASS', (psuj, w)
        szw('rozpakuj', g / 'a.szw', g / 'wy', '--haslo', 'x')
        assert odcisk(g / 'wy/dane') == wzor, psuj
        bez_smieci(g)
        s.zamknij()


def test_zmiana_zrodel(f):
    """Między przerwaniem a wznowieniem zmienił się plik: do archiwum trafia nowa treść, a źródła nie idą do Kosza bez pokrycia."""
    d = duze(f / 'dane', 100, 3)
    (f / 'a').mkdir()
    s = Serwer(**konto(f))
    s.slij({'cmd': 'spakuj', 'id': 'z1', 'wejscie': [str(d)], 'cel': str(f / 'a/a.szw'), **MALE})
    zapisane_bloki(s, 'z1', f / 'a')
    zabij(s)
    (d / 'duzy0.txt').write_text('całkiem inna treść', 'utf-8')
    (d / 'maly1.txt').unlink()
    (d / 'nowy.txt').write_text('dopisany')
    s = Serwer(**konto(f))
    w = s.koniec(przejmij(s)[0]['id'])
    assert w['ok'] and w['wynik']['plikow'] == 304, w
    szw('rozpakuj', f / 'a/a.szw', f / 'wy')
    assert odcisk(f / 'wy/dane') == odcisk(d)
    s.zamknij()


def test_rozpakowanie(f):
    """Zabite rozpakowanie: gotowe pliki zostają, nie ma podwójnych ani tymczasowych. Szw, zip, 7z i archiwum w archiwum."""
    d = duze(f / 'dane', 500, 4)  # mniejsze rozpakowuje się, zanim da się je przerwać
    wzor = odcisk(d)
    for r in ('szw', 'zip', '7z', 'gniazdo'):
        a = f / f'a.{r}'
        if r == 'gniazdo':
            szw('spakuj', f / 'wn.zip', d, '--format', 'zip', '--poziom', 1)
            (f / 'opis.txt').write_text('opis')
            a = f / 'gniazdo.zip'
            szw('spakuj', a, f / 'wn.zip', f / 'opis.txt', '--format', 'zip', '--poziom', 0)
        else:
            szw('spakuj', a, d, '--format', r, '--poziom', 1)
        s = Serwer(**konto(f, r))
        cel = f / f'wy_{r}'
        s.slij({'cmd': 'rozpakuj', 'id': 'r1', 'archiwum': str(a), 'cel': str(cel), 'kolizja': 'nazwa', 'wewnetrzne': True})
        kon = time.time() + 60
        # młodszych niż 2 s silnik nie zapisuje, a duże pliki są na końcu albo na początku, zależnie od formatu
        while not (list(cel.rglob('duzy*')) and list((f / r).glob('zadania_*.dat'))):
            assert time.time() < kon and not any(w['typ'] == 'koniec' for w in s.wsz), f'{r}: za szybko, nie zdążyłam przerwać'
            if s.p.poll() is None and list(cel.rglob('duzy*')):
                s.slij({'cmd': 'pauza', 'id': 'r1'})
            time.sleep(0.01)
        zabij(s)
        s = Serwer(**konto(f, r))
        z = przejmij(s)
        if z[0]['pauza']:
            s.slij({'cmd': 'wznow', 'id': z[0]['id']})
        w = s.koniec(z[0]['id'])
        assert w['ok'] and not w['wynik']['pominiete'], (r, w)
        o = odcisk(cel)
        if r == 'gniazdo':
            assert o.pop('opis.txt')
        assert {k.replace('dane\\', '', 1): v for k, v in o.items() if k != 'dane'} == wzor, (r, set(o) ^ {'dane\\' + k for k in wzor})
        s.zamknij()


def test_zamykanie_windows(f):
    d = duze(f / 'dane', 100, 5)
    (f / 'a').mkdir()
    s = Serwer(**konto(f))
    s.slij({'cmd': 'spakuj', 'id': 'z1', 'wejscie': [str(d)], 'cel': str(f / 'a/a.szw'), **MALE},
           {'cmd': 'spakuj', 'id': 'z2', 'wejscie': [str(d / 'duzy0.txt')], 'cel': str(f / 'a/b.zip'), 'format': 'zip', 'poziom': 9})
    zapisane_bloki(s, 'z1', f / 'a')
    h = okno(s.p.pid)
    time.sleep(0.6)
    assert U.IsWindowVisible(h), 'bez widocznego okna Windows nie zaczeka'
    # ktoś odwołał zamykanie: praca rusza dalej
    assert U.SendMessageW(h, PYTANIE, 0, 0) == 1
    s.czekaj(lambda w: w['typ'] == 'zawieszone' and w['id'] == 'z1', 20)
    U.SendMessageW(h, KONIEC_SESJI, 0, 0)
    s.czekaj(lambda w: w['typ'] == 'przerwa' and not w['trwa'], 5)
    n = len(s.wsz)
    kon = time.time() + 20
    while not any(w['typ'] == 'postep' and w['id'] == 'z1' and w['zrobione'] > 0 for w in s.wsz[n:]):
        assert time.time() < kon, s.wsz[-3:]
        time.sleep(0.1)
    # prawdziwe zamykanie: po powrocie z komunikatu wszystko jest na dysku
    t = time.time()
    assert U.SendMessageW(h, PYTANIE, 0, 0) == 1 and time.time() - t < 2, 'odpowiedź na pytanie musi być natychmiastowa'
    U.SendMessageW(h, KONIEC_SESJI, 1, 0)
    print(f'    zapis przed zamknięciem: {time.time() - t:.2f} s')
    assert list((f / 'konto').glob('zadania_*.dat'))
    n = len(s.wsz)
    time.sleep(1)
    assert not [w for w in s.wsz[n:] if w['typ'] == 'postep'], 'po zapisaniu nic już nie liczy'
    zabij(s)
    s = Serwer(**konto(f))
    z = przejmij(s)
    # mały zip mógł się skończyć jeszcze przed zamykaniem
    w = {x['cel'][-5:]: s.koniec(x['id']) for x in z}
    assert w['a.szw']['ok'] and w['a.szw']['wynik']['wznowione'] > 0 and w.get('b.zip', {'ok': True})['ok'], w
    szw('rozpakuj', f / 'a/a.szw', f / 'wy')
    assert odcisk(f / 'wy/dane') == odcisk(d)
    assert js('sprawdz', f / 'a/b.zip')['wynik']['stan'] == 'dobre'
    bez_smieci(f / 'a')
    time.sleep(1.2)
    assert not U.IsWindowVisible(okno(s.p.pid)), 'bez zadań okno silnika nie może wstrzymywać Windows'
    s.zamknij()


def test_plan(f):
    d = duze(f / 'dane', 100, 6)
    (f / 'a').mkdir()
    at = f / 'atrapa.txt'
    s = Serwer(**konto(f))
    plan = lambda **p: s.slij({'cmd': 'plan', **p})
    ost = lambda typ: [w for w in s.wsz if w['typ'] == typ][-1]
    s.slij({'cmd': 'spakuj', 'id': 'z1', 'wejscie': [str(d)], 'cel': str(f / 'a/a.szw'), **MALE})
    zapisane_bloki(s, 'z1', f / 'a')
    # przerwa do wskazanej chwili
    plan(co='przerwa', kiedy='teraz', wznow_o=int(time.time()) + 5)
    s.czekaj(lambda w: w['typ'] == 'zapisane')
    assert ost('przerwa')['trwa'] and ost('przerwa')['powod'] == 'plan'
    s.czekaj(lambda w: w['typ'] == 'przerwa' and not w['trwa'], 12)
    # odliczanie i odwołanie
    plan(co='wylacz', kiedy='teraz')
    s.czekaj(lambda w: w['typ'] == 'plan' and w['plan'] and w['plan']['zostalo'] is not None, 5)
    s.slij({'cmd': 'plan_anuluj'})
    time.sleep(1.2)
    assert ost('plan')['plan'] is None
    # złe plany
    for p in ({'co': 'wylacz', 'kiedy': 'godzina', 'o_czasie': 5}, {'co': 'format', 'kiedy': 'teraz'}, {'co': 'przerwa', 'kiedy': 'teraz', 'wznow_o': 9}):
        n = len(s.wsz)
        plan(**p)
        while not any(w['typ'] == 'plan' for w in s.wsz[n:]):
            time.sleep(0.05)
        assert ost('plan')['uwaga'] and ost('plan')['plan'] is None, p
    time.sleep(11)
    assert not at.exists(), 'odwołane wyłączenie się wykonało'
    # wyłączenie w trakcie pracy: najpierw zapis, potem polecenie
    if any(w['typ'] == 'koniec' for w in s.wsz):
        s.slij({'cmd': 'spakuj', 'id': 'z2', 'wejscie': [str(d)], 'cel': str(f / 'a/b.szw'), **MALE})
        time.sleep(3)
    plan(co='wylacz', kiedy='teraz')
    kon = time.time() + 40
    while not at.exists():
        assert time.time() < kon, s.wsz[-5:]
        time.sleep(0.1)
    assert ost('przerwa')['powod'] == 'wylaczenie' and ost('przerwa')['trwa'] and list((f / 'konto').glob('zadania_*.dat'))
    zabij(s)
    at.unlink()
    # po starcie: dokończenie i wyłączenie po zadaniach
    s = Serwer(**konto(f))
    z = przejmij(s)
    assert len(z) == 1, z
    plan(co='wylacz', kiedy='po_zadaniach')
    assert s.koniec(z[0]['id'])['ok'] and not at.exists()
    w = s.czekaj(lambda w: w['typ'] == 'plan' and w['plan'] and w['plan']['zostalo'] is not None, 5)
    assert w['plan']['zostalo'] > 50, w
    # zamknięcie okna odwołuje wyłączenie
    assert s.zamknij() == 0 and not at.exists()


def test_wylacz_po_zadaniach(f):
    """Włącznik bez zadań czeka, anulowane zadanie nie liczy się za skończone, a nowe zadanie cofa odliczanie."""
    d = duze(f / 'dane', 40, 10)
    (f / 'maly.txt').write_text('mały plik ' * 1000)
    s = Serwer(**konto(f))
    ost = lambda: [w for w in s.wsz if w['typ'] == 'plan'][-1]['plan']
    maly = lambda id: s.slij({'cmd': 'spakuj', 'id': id, 'wejscie': [str(f / 'maly.txt')], 'cel': str(f / f'{id}.szw')})
    odlicza = lambda w: w['typ'] == 'plan' and w['plan'] and w['plan']['zostalo'] is not None
    maly('m0')
    assert s.koniec('m0')['ok']
    s.slij({'cmd': 'plan', 'co': 'wylacz', 'kiedy': 'po_zadaniach'})
    time.sleep(2.5)
    assert ost() and ost()['zostalo'] is None, 'odlicza bez zadań'
    s.slij({'cmd': 'spakuj', 'id': 'z1', 'wejscie': [str(d)], 'cel': str(f / 'a.szw'), **MALE})
    s.czekaj(lambda w: w['typ'] == 'postep' and w['id'] == 'z1')
    s.slij({'cmd': 'anuluj', 'id': 'z1'})
    assert s.koniec('z1')['anulowane']
    time.sleep(2)
    assert ost()['zostalo'] is None, 'anulowane zadanie uruchomiło odliczanie'
    maly('m1')
    assert s.koniec('m1')['ok']
    s.czekaj(odlicza, 5)
    s.slij({'cmd': 'spakuj', 'id': 'z2', 'wejscie': [str(d)], 'cel': str(f / 'b.szw'), **MALE})
    s.czekaj(lambda w: w['typ'] == 'postep' and w['id'] == 'z2')
    time.sleep(1.2)
    assert ost()['zostalo'] is None, 'nowe zadanie nie cofnęło odliczania'
    n = len(s.wsz)
    assert s.koniec('z2')['ok']
    kon = time.time() + 5
    while not any(odlicza(w) for w in s.wsz[n:]):
        assert time.time() < kon, s.wsz[-5:]
        time.sleep(0.1)
    s.slij({'cmd': 'plan_anuluj'})
    assert s.zamknij() == 0 and not (f / 'atrapa.txt').exists()


def test_przerwa_i_zamkniecie(f):
    """„Przerwij i wznów później”: silnik kończy się od razu, a zadania czekają na następne uruchomienie."""
    d = duze(f / 'dane', 100, 7)
    (f / 'a').mkdir()
    s = Serwer(**konto(f))
    s.slij({'cmd': 'spakuj', 'id': 'z1', 'wejscie': [str(d)], 'cel': str(f / 'a/a.szw'), **MALE})
    zapisane_bloki(s, 'z1', f / 'a')
    s.slij({'cmd': 'przerwij_wszystko'})
    s.czekaj(lambda w: w['typ'] == 'zapisane', 20)
    t = time.time()
    assert s.zamknij(10) == 0 and time.time() - t < 5
    # anulowanie po ponownym starcie sprząta wszystko
    s = Serwer(**konto(f))
    z = przejmij(s)
    s.slij({'cmd': 'anuluj', 'id': z[0]['id']})
    assert s.koniec(z[0]['id'])['anulowane']
    time.sleep(0.5)
    assert not list((f / 'a').iterdir()), list((f / 'a').iterdir())
    s.zamknij()
    assert not list((f / 'konto').glob('zadania_*'))
    # drugi silnik nie zabiera zadań działającemu
    a = Serwer(**konto(f))
    a.slij({'cmd': 'spakuj', 'id': 'z1', 'wejscie': [str(d)], 'cel': str(f / 'a/a.szw'), **MALE})
    zapisane_bloki(a, 'z1', f / 'a')
    b = Serwer(**konto(f))
    assert przejmij(b) == []
    b.zamknij()
    assert a.koniec('z1')['ok']
    a.zamknij()


def test_powtarzajaca_sie_awaria(f):
    d = duze(f / 'dane', 100, 8)
    (f / 'a').mkdir()
    s = Serwer(**konto(f))
    s.slij({'cmd': 'spakuj', 'id': 'z1', 'wejscie': [str(d)], 'cel': str(f / 'a/a.szw'), **MALE})
    zapisane_bloki(s, 'z1', f / 'a')
    for i in range(3):
        zabij(s)
        s = Serwer(**konto(f))
        z = przejmij(s)
        assert len(z) == 1 and (z[0]['stoi'] is None) == (i < 2), (i, z)
        if i < 2:
            s.czekaj(lambda w: w['typ'] == 'postep' and w['id'] == z[0]['id'])
            time.sleep(1.5)
    assert z[0]['stoi']['powod'] == 'awarie'
    time.sleep(1)
    assert not any(w['typ'] == 'postep' for w in s.wsz), 'po trzech awariach bez zgody nic nie rusza'
    s.slij({'cmd': 'wznow', 'id': z[0]['id']})
    w = s.koniec(z[0]['id'], 240)
    assert w['ok'] and w['wynik']['wznowione'] > 0, w
    s.zamknij()


def test_anulowanie_bez_dysku(f):
    """Zadanie anulowane przy odłączonym dysku sprząta po sobie, gdy dysk wróci, także po ponownym starcie silnika."""
    d = duze(f / 'dane', 100, 10)
    (f / 'dysk').mkdir()
    zajete = ctypes.windll.kernel32.GetLogicalDrives()
    lit = next(x for x in 'QRTUWXYZ' if not zajete >> (ord(x) - 65) & 1) + ':'
    subst = lambda *a: subprocess.run(['subst', lit, *a], check=True, creationflags=c.UKRYTE)
    subst(str(f / 'dysk'))
    jest = True
    try:
        s = Serwer(**konto(f))
        s.slij({'cmd': 'spakuj', 'id': 'p1', 'wejscie': [str(d)], 'cel': f'{lit}\\a.szw', **MALE})
        zapisane_bloki(s, 'p1', f / 'dysk')
        subst('/d')
        jest = False
        s.czekaj(lambda w: w['typ'] == 'przerwane' and w['powod'] == 'dysk', 120)
        s.slij({'cmd': 'anuluj', 'id': 'p1'})
        assert s.koniec('p1')['anulowane']
        s.zamknij()
        assert list((f / 'dysk').glob('*.dz'))
        subst(str(f / 'dysk'))
        jest = True
        s = Serwer(**konto(f))
        assert przejmij(s) == []
        kon = time.time() + 20
        while list((f / 'dysk').iterdir()) and time.time() < kon:
            time.sleep(0.3)
        assert not list((f / 'dysk').iterdir()), list((f / 'dysk').iterdir())
        s.zamknij()
        assert not [p for p in (f / 'konto').iterdir() if p.name.startswith('zadania_')]
    finally:
        if jest:
            subst('/d')


def test_znikniety_dysk(f):
    """Dysk to folder podpięty pod literę: odłączenie w trakcie, powrót i samoczynne wznowienie."""
    d = duze(f / 'dane', 200, 9)
    szw('spakuj', f / 'a.zip', d, '--format', 'zip', '--poziom', 1)
    (f / 'dysk').mkdir()
    zajete = ctypes.windll.kernel32.GetLogicalDrives()
    lit = next(x for x in 'QRTUWXYZ' if not zajete >> (ord(x) - 65) & 1) + ':'
    podlacz = lambda: subprocess.run(['subst', lit, str(f / 'dysk')], check=True, creationflags=c.UKRYTE)
    odlacz = lambda: subprocess.run(['subst', lit, '/d'], check=True, creationflags=c.UKRYTE)
    podlacz()
    jest = True
    try:
        s = Serwer(**konto(f))
        s.slij({'cmd': 'rozpakuj', 'id': 'r1', 'archiwum': str(f / 'a.zip'), 'cel': f'{lit}\\wy', 'kolizja': 'nazwa'})
        while not (f / 'dysk/wy/dane').exists() or not list((f / 'dysk/wy/dane').glob('duzy*')):
            assert not any(w['typ'] == 'koniec' for w in s.wsz), 'za szybko'
            time.sleep(0.02)
        odlacz()
        jest = False
        w = s.czekaj(lambda w: w['typ'] in ('przerwane', 'koniec') and w['id'] == 'r1', 60)
        assert w['typ'] == 'przerwane' and w['powod'] == 'dysk', w
        time.sleep(3)
        assert not any(w['typ'] == 'podjete' for w in s.wsz)
        podlacz()
        jest = True
        s.czekaj(lambda w: w['typ'] == 'podjete', 15)
        w = s.koniec('r1')
        assert w['ok'] and not w['wynik']['pominiete'], w
        assert odcisk(f / 'dysk/wy/dane') == odcisk(d)
        bez_smieci(f / 'dysk')
        # pakowanie na znikający dysk: gotowe bloki zostają
        s.slij({'cmd': 'spakuj', 'id': 'p1', 'wejscie': [str(d)], 'cel': f'{lit}\\a.szw', **MALE})
        zapisane_bloki(s, 'p1', f / 'dysk')
        odlacz()
        jest = False
        w = s.czekaj(lambda w: w['typ'] in ('przerwane', 'koniec') and w['id'] == 'p1', 120)
        assert w['typ'] == 'przerwane' and w['powod'] == 'dysk', w
        # silnik zabity, gdy dysku nie ma: po starcie zadanie czeka na dysk
        zabij(s)
        s = Serwer(**konto(f))
        z = przejmij(s)
        assert len(z) == 1 and z[0]['stoi']['powod'] == 'dysk', z
        podlacz()
        jest = True
        w = s.koniec(z[0]['id'])
        assert w['ok'] and w['wynik']['wznowione'] > 0 and w['wynik']['test'] == 'PASS', w
        s.zamknij()
        bez_smieci(f / 'dysk')
    finally:
        if jest:
            odlacz()


def wolna_litera():
    zajete = ctypes.windll.kernel32.GetLogicalDrives()
    return next(x for x in 'QRTUWXYZ' if not zajete >> (ord(x) - 65) & 1) + ':'


def test_wznow_bez_dysku_tymczasowego(f):
    """„Wznów” kliknięte, gdy dysku z plikiem tymczasowym jeszcze nie ma, nie może skasować postępu po jego powrocie."""
    d = duze(f / 'dane', 100, 11)
    (f / 'a').mkdir()
    szybki = Path(os.environ.get('SZW_TEST_TMP') or r'E:\szw_test_tmp')
    szybki.mkdir()
    lit, jest = wolna_litera(), True
    subst = lambda *a: subprocess.run(['subst', lit, *a], check=True, creationflags=c.UKRYTE)
    subst(str(szybki))
    try:
        s = Serwer(**konto(f))
        s.slij({'cmd': 'spakuj', 'id': 'z1', 'wejscie': [str(d)], 'cel': str(f / 'a/a.szw'), **MALE, 'tmp_folder': lit + '\\'})
        zapisane_bloki(s, 'z1', szybki)
        subst('/d')
        jest = False
        stoi = lambda: [w for w in s.wsz if w['typ'] == 'przerwane']
        s.czekaj(lambda w: w['typ'] == 'przerwane' and w['powod'] == 'dysk', 120)
        ile = len(stoi())
        s.slij({'cmd': 'wznow', 'id': 'z1'})
        kon = time.time() + 30
        while len(stoi()) == ile:
            assert time.time() < kon and not any(w['typ'] == 'koniec' for w in s.wsz), s.wsz[-5:]
            time.sleep(0.05)
        assert stoi()[-1]['powod'] == 'dysk', stoi()[-1]
        subst(str(szybki))
        jest = True
        w = s.koniec('z1')
        assert w['ok'] and w['wynik']['wznowione'] > 0 and w['wynik']['test'] == 'PASS', w
        s.zamknij()
        bez_smieci(f / 'a')
        assert not list(szybki.iterdir())
    finally:
        if jest:
            subst('/d')
        shutil.rmtree(szybki, ignore_errors=True)


def test_cudzy_plik_w_kolejce(f):
    """Plik, który pojawił się pod nazwą archiwum, gdy zadanie czekało w kolejce, nie może zostać zastąpiony."""
    (f / 'x.txt').write_text('treść ' * 1000)
    s = Serwer(**konto(f))
    s.slij({'cmd': 'przerwij_wszystko'})
    s.czekaj(lambda w: w['typ'] == 'zapisane', 20)
    (f / 'zastap.szw').write_bytes(b'stare')
    for n, form in (('a.szw', 'szw'), ('b.zip', 'zip'), ('zastap.szw', 'szw')):
        s.slij({'cmd': 'spakuj', 'id': n, 'wejscie': [str(f / 'x.txt')], 'cel': str(f / n), 'format': form})
    s.czekaj(lambda w: w['typ'] == 'czeka' and w['id'] == 'zastap.szw', 10)
    for n in ('a.szw', 'b.zip'):
        (f / n).write_bytes(b'cudze dane')
    s.slij({'cmd': 'wznow_wszystko'})
    for n in ('a.szw', 'b.zip'):
        w = s.koniec(n)
        assert w['ok'] and ' (2).' in w['wynik']['plik'] and 'inny plik' in w['wynik']['uwaga'], w
        assert (f / n).read_bytes() == b'cudze dane'
    # plik, który był tam od początku, użytkownik zastępuje świadomie
    assert s.koniec('zastap.szw')['wynik']['plik'].endswith('zastap.szw') and (f / 'zastap.szw').stat().st_size > 10
    s.zamknij()


def test_smieci_po_zabitym(f):
    """Pliki `.szw_PID_NR.tmp` po zabitym silniku znikają z folderu tymczasowego i z podfolderów rozpakowania."""
    d = duze(f / 'dane', 200, 12)
    (f / 'a').mkdir()
    szybki = Path(os.environ.get('SZW_TEST_TMP') or r'E:\szw_test_tmp')
    szybki.mkdir()
    try:
        for anuluj in (True, False):
            s = Serwer(**konto(f))
            s.slij({'cmd': 'spakuj', 'id': 'z1', 'wejscie': [str(d)], 'cel': str(f / 'a/a.7z'), 'format': '7z', 'poziom': 7, 'tmp_folder': str(szybki)})
            s.czekaj(lambda w: w['typ'] == 'postep' and w['wynik_dotad'] > 0, 300)
            kon = time.time() + 30
            while not list((f / 'konto').glob('zadania_*.dat')):
                assert time.time() < kon, 'lista zadań nie powstała'
                time.sleep(0.1)
            zabij(s)
            smiec = [x / f'.szw_{s.p.pid:x}_7.tmp' for x in (szybki, f / 'a')]
            for x in smiec:
                x.write_bytes(b'x')
            cudzy = szybki / '.szw_1_7.tmp'
            cudzy.write_bytes(b'x')
            s = Serwer(**konto(f))
            id = przejmij(s)[0]['id']
            if anuluj:
                s.slij({'cmd': 'anuluj', 'id': id})
            assert s.koniec(id)['ok'] != anuluj
            s.zamknij()
            assert not any(x.exists() for x in smiec) and cudzy.exists(), smiec
            cudzy.unlink()
            assert not list(szybki.iterdir()), list(szybki.iterdir())
        # anulowane rozpakowanie: plik tymczasowy leży głębiej
        szw('spakuj', f / 'b.szw', d, '--poziom', 1)
        s = Serwer(**konto(f))
        s.slij({'cmd': 'przerwij_wszystko'})
        s.czekaj(lambda w: w['typ'] == 'zapisane', 20)
        s.slij({'cmd': 'rozpakuj', 'id': 'r1', 'archiwum': str(f / 'b.szw'), 'cel': str(f / 'wy')})
        s.slij({'cmd': 'wznow_wszystko'})
        s.czekaj(lambda w: w['typ'] == 'postep' and w['id'] == 'r1', 30)
        s.slij({'cmd': 'przerwij_wszystko'})
        w = s.czekaj(lambda w: w['typ'] in ('zawieszone', 'koniec') and w['id'] == 'r1', 60)
        if w['typ'] == 'koniec':
            return print('    NOT_RUN: rozpakowanie skończyło się przed przerwą')
        s.czekaj(lambda w: w['typ'] == 'zapisane' and s.wsz.count(w) > 1, 60)  # pierwsza była z początku
        zabij(s)
        (f / 'wy/dane/sub').mkdir(parents=True, exist_ok=True)
        smiec = f / f'wy/dane/sub/.szw_{s.p.pid:x}_7.tmp'
        smiec.write_bytes(b'x')
        s = Serwer(**konto(f))
        id = przejmij(s)[0]['id']
        s.slij({'cmd': 'anuluj', 'id': id})
        assert s.koniec(id)['anulowane']
        kon = time.time() + 15
        while smiec.exists():
            assert time.time() < kon, 'plik tymczasowy został w podfolderze'
            time.sleep(0.2)
        time.sleep(1.5)
        s.zamknij()
        assert not list((f / 'konto').glob('zadania_*'))
    finally:
        shutil.rmtree(szybki, ignore_errors=True)


def test_wylaczenie_czeka_na_innych(f):
    """„Wyłącz po zadaniach” czeka na drugi silnik, a nowy plan zdejmuje przerwę po poprzednim wyłączaniu."""
    d = duze(f / 'dane', 100, 13)
    (f / 'maly.txt').write_text('mały plik ' * 1000)
    a = Serwer(**konto(f))
    a.slij({'cmd': 'spakuj', 'id': 'z1', 'wejscie': [str(d)], 'cel': str(f / 'a.szw'), **MALE})
    kon = time.time() + 60
    while not list((f / 'konto').glob('zadania_*.dat')):
        assert time.time() < kon
        time.sleep(0.1)
    b = Serwer(**konto(f))
    b.slij({'cmd': 'plan', 'co': 'wylacz', 'kiedy': 'po_zadaniach'})
    assert b.zrob('m1', 'spakuj', wejscie=[str(f / 'maly.txt')], cel=str(f / 'm.szw'))['ok']
    time.sleep(2)
    odlicza = lambda: any(w['typ'] == 'plan' and w['plan'] and w['plan']['zostalo'] is not None for w in b.wsz)
    assert not any(w['typ'] == 'koniec' for w in a.wsz), 'za mało danych w teście'
    assert not odlicza(), 'odliczanie ruszyło, choć drugi silnik pracuje'
    assert a.koniec('z1')['ok']
    a.zamknij()
    b.czekaj(lambda w: w['typ'] == 'plan' and w['plan'] and w['plan']['zostalo'] is not None, 10)
    b.slij({'cmd': 'plan_anuluj'})
    # wyłączanie w toku i nowy plan
    b.slij({'cmd': 'plan', 'co': 'wylacz', 'kiedy': 'teraz'})
    b.czekaj(lambda w: w['typ'] == 'przerwa' and w['trwa'] and w['powod'] == 'wylaczenie', 20)
    b.slij({'cmd': 'plan', 'co': 'przerwa', 'kiedy': 'godzina', 'o_czasie': int(time.time()) + 3600})
    b.czekaj(lambda w: w['typ'] == 'przerwa' and not w['trwa'], 10)
    b.zamknij()


def wspolny_dysk(t):
    """Testy z literą dysku albo folderem na E: idą po kolei, także gdy seria puszcza kilka testów naraz."""
    p = open(c.BAZA.parent / 'dysk.blokada', 'a+b')
    if any(x in inspect.getsource(t) for x in ('subst', 'szybki')):
        while True:
            try:
                p.seek(0)
                msvcrt.locking(p.fileno(), msvcrt.LK_NBLCK, 1)
                break
            except OSError:
                time.sleep(0.5)
        # przerwana seria zostawia swój folder; pod blokadą nikt inny go nie używa
        shutil.rmtree(r'E:\szw_test_tmp', ignore_errors=True)
    return p  # zamknięcie pliku zwalnia blokadę


if __name__ == '__main__':
    zle = 0
    for n, t in list(globals().items()):
        if n.startswith('test_') and callable(t) and (not c.ARG or n in c.ARG):
            f = c.BAZA / n
            f.mkdir(parents=True)
            blokada = wspolny_dysk(t)
            t0 = time.time()
            try:
                t(f)
                print(f'PASS {n} ({time.time() - t0:.1f} s)', flush=True)
                shutil.rmtree(f, ignore_errors=True)
            except Exception:
                zle += 1
                print(f'FAIL {n} (pliki: {f})\n{traceback.format_exc()[-1800:]}', flush=True)
            blokada.close()
    if not zle:
        shutil.rmtree(c.BAZA, ignore_errors=True)
    sys.exit(1 if zle else 0)
