       IDENTIFICATION DIVISION.
       PROGRAM-ID. T.
       ENVIRONMENT DIVISION.
       INPUT-OUTPUT SECTION.
       FILE-CONTROL.
           SELECT F ASSIGN TO "F.DAT".
       DATA DIVISION.
       FILE SECTION.
       FD  F.
       01  F-REC              PIC X(80).
       PROCEDURE DIVISION.
       MAIN-PARA.
           OPEN INPUT F
           READ F AT END DISPLAY "NONE" END-READ
           CLOSE F
           STOP RUN.
