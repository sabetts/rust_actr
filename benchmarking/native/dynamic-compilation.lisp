(in-package :cl-user)

(defparameter *bench-compilation-productions*
  '(G1 G2 I1 I2 P1 P2 GD ID PD GI GP IG IP PG PI))

(defun bench-dynamic-compilation-setup (seed config)
  (declare (ignore config))
  (bench-set-seed seed))

(defun bench-dynamic-compilation-block (config)
  (declare (ignore config))
  (loop for production in *bench-compilation-productions*
        collect
        (let ((reset-started (bench-now-ns)))
          (reset)
          (let ((reset-ns (bench-elapsed-ns reset-started))
                (setup-started (bench-now-ns)))
            (penable-fct (list production))
            (let ((setup-ns (bench-elapsed-ns setup-started))
                  (run-started (bench-now-ns)))
              (run 0.1)
              (let ((run-ns (bench-elapsed-ns run-started)))
                (bench-time-trial reset-ns setup-ns run-ns nil)))))))
