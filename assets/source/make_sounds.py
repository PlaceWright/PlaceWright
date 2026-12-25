"""Makes the characters' sounds in assets/sounds, but for the death sound, from noise and tones.

Run with the folder to write to. It needs numpy and scipy.
"""
import sys, wave, numpy as np
from scipy.signal import butter, sosfilt
R=22050; rng=np.random.default_rng(7); out=sys.argv[1]
def noise(n): return rng.standard_normal(n)
def band(x,lo,hi,o=2,loop=False):
    kind,f=('lowpass',hi) if lo is None else (('highpass',lo) if hi is None else ('bandpass',[lo,hi]))
    s=butter(o,f,kind,fs=R,output='sos')
    if loop: return sosfilt(s,np.concatenate([x,x]))[len(x):]
    return sosfilt(s,x)
def norm(x,p): return x/np.max(np.abs(x))*p
def env(n,a,d): t=np.arange(n)/R; return np.minimum(t/a,1)*np.exp(-np.maximum(t-a,0)/d)
def save(name,x):
    x=(np.clip(x,-1,1)*32767).astype('<i2')
    w=wave.open(f'{out}/{name}.wav','wb'); w.setnchannels(1); w.setsampwidth(2); w.setframerate(R); w.writeframes(x.tobytes()); w.close(); print(name,len(x)/R)
def tone(f0,f1,n,d): 
    f=f1+(f0-f1)*np.exp(-np.arange(n)/R/d); return np.sin(2*np.pi*np.cumsum(f)/R)
def fade(x,n=200): x=x.copy(); x[-n:]*=np.linspace(1,0,n); return x
def step(n,body,grit,d):
    return norm(tone(body*1.7,body,n,.02)*env(n,.002,d),1)*.7+norm(band(noise(n),500,grit),1)*env(n,.001,d*.6)*.45
# played at 1.85: two steps, a little unlike
n=int(1.2*R); x=np.zeros(n)
for at,b,g in ((0.02,62,2200),(0.62,56,1900)):
    s=fade(step(int(.3*R),b,g,.05)); i=int(at*R); x[i:i+len(s)]+=s
save('running',norm(x,.5))
n=int(1.0*R); x=np.zeros(n)
for at,b in ((0.02,190),(0.27,170),(0.52,205),(0.77,165)):
    m=int(.2*R); s=norm(tone(b*1.2,b,m,.02)*env(m,.002,.03),.7)+norm(band(noise(m),700,2600),1)*env(m,.004,.045)*.4
    s=fade(s); i=int(at*R); x[i:i+len(s)]+=s
save('climbing',norm(x,.4))
n=int(.32*R); t=np.arange(n)/R
x=norm(band(noise(n),500,1600),1)*np.sin(np.pi*np.clip(t/.3,0,1))**2*.5+norm(tone(150,330,n,.08)*env(n,.03,.07),.45)
save('jumping',norm(fade(x),.45))
n=int(.4*R); x=norm(tone(150,48,n,.03)*env(n,.002,.09),.9)+norm(band(noise(n),None,1500),1)*env(n,.001,.05)*.5
save('landing',norm(fade(x),.6))
n=3*R; t=np.arange(n)/R; w=norm(band(noise(n),180,900,loop=True),1); h=norm(band(noise(n),900,2600,loop=True),1)
g=1+.25*np.sin(2*np.pi*t/3)+.15*np.sin(2*np.pi*2*t/3+1)
save('falling',norm(w*g+h*.3*g*g,.5))
n=2*R; t=np.arange(n)/R; p=np.sin(np.pi*t)**2
x=norm(band(noise(n),250,1400,loop=True),1)*(.15+.85*p)+norm(band(noise(n),1400,4000,loop=True),1)*.25*p**3
save('swimming',norm(x,.4))
n=int(1.1*R); x=norm(band(noise(n),None,5000),1)*env(n,.008,.16)+norm(tone(140,60,n,.05)*env(n,.004,.1),.6)
for k in range(26):
    m=int(.06*R); i=int(rng.uniform(.12,.95)*R); f=rng.uniform(450,1300)
    s=np.sin(2*np.pi*np.cumsum(f*(1+np.arange(m)/m*.5))/R)*np.sin(np.pi*np.arange(m)/m)**2*.13*np.exp(-i/R*1.5)
    e=min(n,i+m); x[i:e]+=s[:e-i]
save('splash',norm(fade(x,900),.6))
n=int(.45*R); t=np.arange(n)/R; x=norm(band(noise(n),400,2400),1)*(np.sin(np.pi*np.clip(t/.2,0,1))**2+.7*np.sin(np.pi*np.clip((t-.2)/.24,0,1))**2)
save('getting_up',norm(fade(x),.35))
