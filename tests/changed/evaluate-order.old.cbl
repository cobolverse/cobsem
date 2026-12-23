       IDENTIFICATION DIVISION.
       PROGRAM-ID. T.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01  A                  PIC 9(4) VALUE 7.
       01  B                  PIC 9(4) VALUE 12.
       01  T                  PIC X(10) VALUE "HELLO".
       PROCEDURE DIVISION.
       MAIN-PARA.
           EVALUATE TRUE
               WHEN A > 5 DISPLAY "FIVE"
               WHEN A > 1 DISPLAY "ONE"
           END-EVALUATE
           STOP RUN.
