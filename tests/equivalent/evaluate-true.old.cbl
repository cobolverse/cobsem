       IDENTIFICATION DIVISION.
       PROGRAM-ID. T.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01  A                   PIC 9(4) VALUE 7.
       01  B                   PIC 9(4) VALUE 12.
       01  C                   PIC X(4) VALUE "AB".
           88  C-AB            VALUE "AB".
           88  C-LOW           VALUE "AA" THRU "AZ".
       01  I                   PIC 99.
       01  G1.
           05  X1              PIC 9(3) VALUE 5.
           05  Y1              PIC X(3) VALUE "ONE".
       01  G2.
           05  Y1              PIC X(5).
           05  X1              PIC 9(5).
       PROCEDURE DIVISION.
       MAIN-PARA.
           EVALUATE TRUE
               WHEN A > 10 DISPLAY "BIG"
               WHEN C-AB DISPLAY "AB"
           END-EVALUATE
           EVALUATE TRUE ALSO TRUE
               WHEN A > 1 ALSO B > 1 DISPLAY "BOTH"
               WHEN ANY ALSO B > 1 DISPLAY "B"
           END-EVALUATE
           STOP RUN.
