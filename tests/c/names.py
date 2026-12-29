# Answers every question about a name: over UDP with too little and the mark for that,
# over TCP with 100 addresses, in two pieces.
import socket,struct,threading
def answer(q,n,tc):
    end=q.index(b'\0',12)+5
    return q[:2]+bytes([0x81|(2 if tc else 0),0x80])+q[4:6]+struct.pack('>HHH',n,0,0)+q[12:end]+b''.join(b'\xc0\x0c\0\1\0\1\0\0\0\x3c\0\4'+bytes([10,0,i//256,i%256]) for i in range(n))
def kind(q): e=q.index(b'\0',12); return q[e+2]
u=socket.socket(socket.AF_INET,socket.SOCK_DGRAM); u.bind(('127.0.0.1',53))
t=socket.socket(); t.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1); t.bind(('127.0.0.1',53)); t.listen()
def tcp():
    while True:
        c,_=t.accept(); d=c.recv(2); q=c.recv(struct.unpack('>H',d)[0]); a=answer(q,100 if kind(q)==1 else 0,False); a=struct.pack('>H',len(a))+a
        c.sendall(a[:700]); c.sendall(a[700:]); c.close()
threading.Thread(target=tcp,daemon=True).start()
print('ready', flush=True)
while True:
    q,a=u.recvfrom(600); u.sendto(answer(q,3 if kind(q)==1 else 0,kind(q)==1),a)
