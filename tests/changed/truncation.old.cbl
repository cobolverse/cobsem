       IDENTIFICATION DIVISION.
       PROGRAM-ID. T.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01  A                  PIC 9(4) VALUE 7.
       01  B                  PIC 9(4) VALUE 12.
       01  T                  PIC X(10) VALUE "HELLO".
       01  T2                 PIC X(10).
       PROCEDURE DIVISION.
       MAIN-PARA.
           MOVE T TO T2
           DISPLAY T2
           STOP RUN.
