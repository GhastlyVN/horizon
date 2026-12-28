"""Small Tkinter window over core.py. Run: python app.py"""
import threading
import tkinter as tk
from tkinter import ttk

import core

root = tk.Tk()
root.title("Horizon Next (thử nghiệm)")
status = tk.StringVar(value="Sẵn sàng")
user, password, minecraft = tk.StringVar(), tk.StringVar(), tk.StringVar()
projects = []


def say(text):
    root.after(0, status.set, text)


def background(work):
    def run():
        try:
            work()
        except Exception as error:
            say(f"Lỗi: {error}")
    threading.Thread(target=run, daemon=True).start()


def start():
    name, secret, folder = user.get(), password.get(), minecraft.get().strip()
    password.set("")

    def work():
        say("Đang đăng nhập Ely.by...")
        session = core.ely_login(name, secret)
        game = core.install(say)
        core.prepare(game, folder, say)
        core.play(game, session)
        say("Đã mở game")
    background(work)


def load():
    def work():
        found = core.catalog()

        def show():
            projects[:] = found
            box.delete(0, "end")
            for p in found:
                box.insert("end", f"[{p['kind']}] {p['name']}")
        root.after(0, show)
        say(f"{len(found)} add-on")
    background(work)


def add():
    if box.curselection():
        project = projects[box.curselection()[0]]
        background(lambda: say("Đã cài " + core.add_content(project)))


frame = ttk.Frame(root, padding=12)
frame.pack(fill="both", expand=True)
for label, variable, hidden in (("Tài khoản Ely.by", user, ""), ("Mật khẩu", password, "*"),
                                ("Thư mục .minecraft (bỏ trống = mặc định)", minecraft, "")):
    ttk.Label(frame, text=label).pack(anchor="w")
    ttk.Entry(frame, textvariable=variable, show=hidden, width=48).pack(fill="x")
ttk.Button(frame, text="Chơi", command=start).pack(fill="x", pady=6)
ttk.Button(frame, text="Tải danh sách mod / shader / resource pack", command=load).pack(fill="x")
box = tk.Listbox(frame, height=10)
box.pack(fill="both", expand=True, pady=4)
ttk.Button(frame, text="Cài mục đã chọn", command=add).pack(fill="x")
ttk.Label(frame, textvariable=status, wraplength=380).pack(anchor="w", pady=6)
root.mainloop()
