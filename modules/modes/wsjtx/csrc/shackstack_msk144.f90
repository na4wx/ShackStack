! shackstack-msk144 FILE.raw DATADIR: decodes one period of MSK144 (12 kHz, 16-bit,
! no header) with WSJT-X's real-time decoder, block by block as its GUI does.
! GPL-3.0-or-later.
program shackstack_msk144
  implicit none
  integer, parameter :: NZ=7168, NMAX=30*12000
  integer*2 audio(NMAX),id2(NZ)
  character*500 path,datadir
  character*12 mycall,hiscall
  character*80 line
  character*37 previous(32)
  real*8 pcoeffs(5)
  real tsec
  integer n,k,i,ios,nutc,ntol,nrxfreq,ndepth,nprevious
  logical*1 bshmsg,btrain,bswl

  call get_command_argument(1,path)
  call get_command_argument(2,datadir)
  open(10,file=trim(path),access='stream',status='old',iostat=ios)
  if(ios.ne.0) stop 2
  inquire(10,size=n)
  n=min(n/2,NMAX)
  read(10) audio(1:n)
  close(10)

  mycall=' '
  hiscall=' '
  pcoeffs=0.d0
  bshmsg=.false.
  btrain=.false.
  bswl=.false.
  nutc=0
  ntol=200
  nrxfreq=1500
  ndepth=3
  nprevious=0
  previous=' '
  k=0
  do while(k.lt.n)
     id2=0
     id2(1:min(NZ,n-k))=audio(k+1:k+min(NZ,n-k))
     tsec=k/12000.0
     line=char(0)
     call mskrtd(id2,nutc,tsec,ntol,nrxfreq,ndepth,mycall,hiscall,bshmsg,     &
          btrain,pcoeffs,bswl,trim(datadir),line)
     i=index(line,char(0))
     if(i.gt.0) line(i:)=' '
     if(len_trim(line).gt.0 .and. nprevious.lt.32) then
        if(.not.any(previous(1:nprevious).eq.line(23:59))) then
           nprevious=nprevious+1
           previous(nprevious)=line(23:59)
           write(*,'(a)') trim(line)
        endif
     endif
     k=k+NZ/2
  enddo
end program shackstack_msk144
