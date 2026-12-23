       IDENTIFICATION DIVISION.
       PROGRAM-ID. T.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01  A                  PIC 9(4) VALUE 7.
       01  B                  PIC 9(4) VALUE 12.
       01  T                  PIC X(10) VALUE "HELLO".
       PROCEDURE DIVISION.
       MAIN-PARA.
           COMPUTE B ROUNDED = A * 3 / 3
           DISPLAY A B
           STOP RUN.
