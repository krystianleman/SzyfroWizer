# Po końcu testu nie zostaje żaden proces: Windows zamyka wszystko, co test uruchomił, także gdy test padnie albo ktoś go zabije.
import ctypes
from ctypes import wintypes as w

K = ctypes.WinDLL('kernel32', use_last_error=True)
K.CreateJobObjectW.restype = K.GetCurrentProcess.restype = w.HANDLE
K.CreateJobObjectW.argtypes = [ctypes.c_void_p, w.LPCWSTR]
K.SetInformationJobObject.argtypes = [w.HANDLE, ctypes.c_int, ctypes.c_void_p, w.DWORD]
K.AssignProcessToJobObject.argtypes = [w.HANDLE, w.HANDLE]


class Podstawowe(ctypes.Structure):
    _fields_ = [('czas_procesu', ctypes.c_int64), ('czas', ctypes.c_int64), ('flagi', w.DWORD), ('min_ws', ctypes.c_size_t), ('max_ws', ctypes.c_size_t),
                ('procesow', w.DWORD), ('rdzenie', ctypes.c_size_t), ('priorytet', w.DWORD), ('szeregowanie', w.DWORD)]


class Rozszerzone(ctypes.Structure):
    _fields_ = [('podstawowe', Podstawowe), ('io', ctypes.c_uint64 * 6), ('pamiec', ctypes.c_size_t * 4)]


_grupa = None  # uchwyt trzyma sam proces: znika razem z nim, a wtedy Windows zamyka resztę grupy


def pilnuj():
    global _grupa
    if _grupa:
        return
    _grupa = K.CreateJobObjectW(None, None)
    x = Rozszerzone()
    x.podstawowe.flagi = 0x2000  # KILL_ON_JOB_CLOSE
    if not (_grupa and K.SetInformationJobObject(_grupa, 9, ctypes.byref(x), ctypes.sizeof(x)) and K.AssignProcessToJobObject(_grupa, K.GetCurrentProcess())):
        raise ctypes.WinError(ctypes.get_last_error())
