       IDENTIFICATION DIVISION.
       PROGRAM-ID. T.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01  G.
           05  G-A              PIC 9(3) VALUE 1.
           05  G-B              PIC X(5) VALUE "X".
       01  H                  PIC X(12).
       PROCEDURE DIVISION.
       MAIN-PARA.
           MOVE G TO H
           DISPLAY H
           STOP RUN.
