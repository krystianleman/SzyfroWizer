# Którą wersję badają testy: RELEASE_FOLDER_WERSJI (ustawia release.py), inaczej najnowszy folder „SzyfroWizer X.XX”.
import os, re
from pathlib import Path

PROJEKT = Path(__file__).resolve().parent.parent


def folder():
    if os.environ.get('RELEASE_FOLDER_WERSJI'):
        return Path(os.environ['RELEASE_FOLDER_WERSJI'])
    w = [p for p in PROJEKT.glob('SzyfroWizer *') if p.is_dir() and re.fullmatch(r'\d+\.\d{2}', p.name.split()[-1])]
    # publiczne repozytorium: testy leżą obok źródeł, bez folderów wersji
    return max(w, key=lambda p: tuple(map(int, p.name.split()[-1].split('.')))) if w else PROJEKT


FOLDER = folder()
ZRODLA = FOLDER / 'zrodla' if (FOLDER / 'zrodla').is_dir() else FOLDER
NUMER = re.findall(r'WERSJA: &str = "([^"]+)"', (ZRODLA / 'cli/src/main.rs').read_text('utf-8'))[0]

# każdy test i skrypt wydania importuje ten plik
import sprzatanie
sprzatanie.pilnuj()
