! shackstack-gen MODE MESSAGE: prints the message as it will be received, then the
! channel symbols, using WSJT-X's own encoders. GPL-3.0-or-later.
program shackstack_gen
  use, intrinsic :: iso_c_binding
  implicit none
  character*8 mode
  character*37 msg,sent37
  character*22 msg22,sent22
  character*23 msg23,sent23
  integer itone(206),itype,ichk,i3,n3,n,iwspr
  integer*1 msgbits(101)
  character(kind=c_char) c65(23),csent65(23)
  interface
     subroutine gen65(msg,ichk,msgsent,itone,itype) bind(c)
       use, intrinsic :: iso_c_binding
       character(kind=c_char) msg(23),msgsent(23)
       integer(c_int) ichk,itone(126),itype
     end subroutine gen65
  end interface

  call get_command_argument(1,mode)
  call get_command_argument(2,msg)
  itone=0
  ichk=0
  itype=0
  msg22=msg(1:22)
  msg23=msg22//char(0)
  select case (trim(mode))
  case ('jt65')
     c65=transfer(msg23,c65)
     call gen65(c65,ichk,csent65,itone,itype)
     sent37=transfer(csent65(1:22),msg22)
     n=126
  case ('jt9')
     call gen9(msg22,ichk,sent22,itone,itype)
     sent37=sent22
     n=85
  case ('jt4')
     call gen4(msg22,ichk,sent22,itone,itype)
     sent37=sent22
     n=206
  case ('q65')
     i3=-1
     n3=-1
     call genq65(msg,ichk,sent37,itone,i3,n3)
     n=85
  case ('fst4','fst4w')
     iwspr=0
     if(trim(mode).eq.'fst4w') iwspr=1
     call genfst4(msg,ichk,sent37,msgbits,itone,iwspr)
     n=160
  case ('msk144')
     call genmsk_128_90(msg,ichk,sent37,itone,itype)
     n=144
     if(itone(41).lt.0) n=40
  case ('wspr')
     call genwspr(msg22,sent22,itone)
     sent37=sent22
     n=162
  case default
     stop 2
  end select
  write(*,'(a)') trim(sent37)
  write(*,'(*(i0,1x))') itone(1:n)
end program shackstack_gen
