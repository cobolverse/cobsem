       IDENTIFICATION DIVISION.
       PROGRAM-ID. T.
       DATA DIVISION.
       LINKAGE SECTION.
       01  P-IN               PIC X(8).
       01  P-OUT              PIC 9(4).
       PROCEDURE DIVISION USING P-IN P-OUT.
       MAIN-PARA.
           MOVE 1 TO P-OUT
           GOBACK.
