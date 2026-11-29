;;; Native Lisp driver for the fan-no-pm benchmark scenario.
;;; Mirrors benchmarking/scenarios.py:fan_no_pm_block.

(in-package :cl-user)

(defparameter *bench-fan-sentences*
  '(("lawyer" "store" t)
    ("captain" "cave" t)
    ("hippie" "church" t)
    ("debutante" "bank" t)
    ("earl" "castle" t)
    ("hippie" "bank" t)
    ("fireman" "park" t)
    ("captain" "park" t)
    ("hippie" "park" t)
    ("fireman" "store" nil)
    ("captain" "store" nil)
    ("giant" "store" nil)
    ("fireman" "bank" nil)
    ("captain" "bank" nil)
    ("giant" "bank" nil)
    ("lawyer" "park" nil)
    ("earl" "park" nil)
    ("giant" "park" nil)))

(defun bench-fan-setup (seed config)
  (declare (ignore config))
  (set-system-parameter-value :starting-parameters (list :seed seed))
  (set-parameter-value :v nil))

(defun bench-fan-trial (term person location)
  (let ((started (bench-now-ns)))
    (reset)
    (let ((reset-ns (bench-elapsed-ns started)))
      (let ((setup-started (bench-now-ns)))
        (set-parameter-value :act nil)
        (set-parameter-value :epl nil)
        (set-parameter-value :pct nil)
        (set-parameter-value :alpha 0.2)
        (pdisable-fct (if (eq term 'person)
                          (list 'retrieve-from-location)
                          (list 'retrieve-from-person)))
        (mod-focus-fct (list 'arg1 person 'arg2 location))
        (let ((setup-ns (bench-elapsed-ns setup-started)))
          (let* ((run-started (bench-now-ns))
                 (run-ns (progn (run 30.0)
                                (bench-elapsed-ns run-started)))
                 (state (buffer-slot-value 'goal 'state)))
            (list :reset-ns reset-ns
                  :setup-ns setup-ns
                  :run-ns run-ns
                  :model-time (get-time t)
                  :outcome state)))))))

(defun bench-fan-block (config)
  (declare (ignore config))
  (loop for term in '(person location)
        append
        (loop for sentence in *bench-fan-sentences*
              collect (bench-fan-trial term
                                       (first sentence)
                                       (second sentence)))))
